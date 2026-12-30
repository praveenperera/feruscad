//! Skins, grips, textures and inlays from `.fcad`, against fresh runs of the same source.
use feruscad::{Design, Printer};
use feruscad_files::parametric::surface_detail::{
    AlongSkin, DetailSide, GripLean, GripStop, HeightRows, InlayHold, InlayPiece, PlannedDrawing,
    SkinReach, SkinSource, SurfaceDetail, TextureOpen, TextureReach, TextureSide,
};
use feruscad_files::parametric::{
    CurvedSolid, Formula, Key, Outcome, ParametricModel, Rebuilt, SurfaceSolid, Transfer,
};
use feruscad_lang::{
    BuildOutcome, FileName, Job, capture,
    parametric::{Capture, Error, lower_with_context, part_key},
    source::Source,
};

const FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");

fn read(_: FileName<'_>) -> std::io::Result<Vec<u8>> {
    Ok(FONT.to_vec())
}

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

/// A driver as text for a run, and as a formula for the model
type Edit<'a> = (&'a str, &'a str, Formula);

fn source(text: &str) -> Source {
    let text = text.replace("\ninput ", "\n/// A choice of the test\ninput ");
    Source::new("detail.fcad", format!("//! Surface details\n{text}"))
}

fn captured(source: &Source) -> Result<Capture, Error> {
    lower_with_context(source, key("model"), &Printer::unmeasured(), &read)
}

fn complete(source: &Source) -> ParametricModel {
    match captured(source).map(Capture::into_complete) {
        Ok(Ok(model)) => model,
        Ok(Err(partial)) => panic!("{:#?}", partial.omissions()),
        Err(why) => panic!("{why:#?}"),
    }
}

/// What a capture says that it leaves out, with a model or without one
fn omissions(source: &Source) -> Vec<Transfer> {
    match captured(source) {
        Ok(capture) => capture.into_complete().unwrap_err().omissions().to_vec(),
        Err(Error::Model(_, omissions)) => omissions,
        Err(why) => panic!("{why:#?}"),
    }
}

fn run(source: &Source, edits: &[Edit<'_>]) -> Design {
    let sizes: Vec<_> = edits
        .iter()
        .map(|(name, text, _)| (name.to_string(), text.to_string()))
        .collect();
    let mut run = capture::run(&Job {
        source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &read,
    })
    .unwrap();
    match run.take_result() {
        BuildOutcome::Design(design) => design,
        other => panic!("{other:?}"),
    }
}

fn same(rebuilt: &Rebuilt, design: &Design) {
    assert_eq!(rebuilt.parts().len(), design.parts().len());
    for part in design.parts() {
        let name = key(part.name().as_str());
        let own = rebuilt.part(&name).unwrap();
        assert_eq!(own.body_count(), part.bodies().len());
        for (body, expected) in own.bodies().zip(part.bodies()) {
            let (a, b) = (body.solid.as_ref(), expected.solid().kernel());
            let (made, wanted) = (a.volume_props(), b.volume_props());
            assert!(wanted.volume > 1.);
            assert!(
                (made.volume - wanted.volume).abs() < 1e-5,
                "{name}: {} and {}",
                made.volume,
                wanted.volume
            );
            assert!(made.center.distance_to(wanted.center) < 1e-6);
            let (made, wanted) = (a.bounds(), b.bounds());
            assert!(made.low.distance_to(wanted.low) < 1e-6);
            assert!(made.high.distance_to(wanted.high) < 1e-6);
        }
    }
}

/// Checks the default and then each edit, from the model and from what the last rebuild left
fn replays(source: &Source, edits: &[&[Edit<'_>]]) -> ParametricModel {
    let model = complete(source);
    let first = model.rebuild().unwrap();
    same(&first, &run(source, &[]));
    let volumes = |own: &Rebuilt| -> Vec<f64> {
        let bodies = own.parts().iter().flat_map(|part| part.bodies());
        bodies
            .map(|body| body.solid.volume_props().volume)
            .collect()
    };
    for edits in edits {
        let mut edited = model.clone();
        for (name, _, value) in *edits {
            edited = edited.with_parameter(&key(name), value.clone()).unwrap();
        }
        let design = run(source, edits);
        let rebuilt = edited.rebuild().unwrap();
        let (now, before) = (volumes(&rebuilt), volumes(&first));
        assert!(now.iter().zip(&before).any(|(a, b)| (a - b).abs() > 1e-3));
        same(&rebuilt, &design);
        same(&edited.rebuild_from(&first).unwrap().0, &design);
    }
    model
}

fn details(model: &ParametricModel) -> Vec<&SurfaceDetail> {
    let bodies = model.parts().iter().filter_map(|part| part.wave2e_body());
    let steps = bodies.flat_map(|body| &body.then);
    steps
        .filter_map(|(_, op)| op.as_detail().map(|(detail,)| &**detail))
        .collect()
}

#[test]
fn a_gripped_knob_with_raised_letters() {
    let source = source(
        r#"
input size: Length = 6mm in 5mm..=8mm
input stick: Length = 0.6mm in 0.4mm..=1mm
input band: Length = 11mm in 8mm..=13mm
input font: Font = "inter.ttf"
let radius = 18mm
fn build() -> Result<Design> {
    let letters = font.draw("VOL", size, align: .Center)?.centered()?
    let blank = cylinder(radius, height: 26mm, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 3.2mm, height: 14mm, at: (0mm, 0mm, -1mm))?)?
    let grip = blank.gripped(on: blank.skin_at(at: front_at(17mm), up: Z)?, length: band)?
    let knob = grip.solid.raised(letters, on: blank.skin_at(at: front_at(5mm), up: Z)?, height: stick)?
    design(parts: [part("knob", knob)?])
}
fn front_at(up: Length) -> Point3 { (0mm, -radius, up) }
"#,
    );
    let model = replays(
        &source,
        &[
            &[("size", "7mm", Formula::mm(7.))],
            &[
                ("stick", "0.8mm", Formula::mm(0.8)),
                ("band", "9mm", Formula::mm(9.)),
            ],
        ],
    );
    let [
        SurfaceDetail::Grip { on: grip, .. },
        SurfaceDetail::Drawn { drawing, on, .. },
    ] = details(&model)[..]
    else {
        panic!("{:?}", details(&model))
    };
    assert_eq!(grip.of, SkinSource::Current);
    assert!(matches!(on.of, SkinSource::Feature(_)));
    assert!(matches!(drawing, PlannedDrawing::Centered(_)));
}

#[test]
fn every_choice_of_a_grip() {
    let source = source(
        r#"
input lean: Angle = 40deg in 20deg..=60deg
input pitch: Length = 3mm in 2mm..=4mm
input run: Length = 1.5mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let post = cylinder(radius: 12mm, height: 20mm, at: (0mm, 0mm, 0mm))?
    let side = post.whole_skin_at(at: (12mm, 0mm, 8mm), up: Z)?
    let band = side.length - 6mm
    let a = post.gripped(on: side.skin, length: band, pattern: .Diagonal(lean), pitch, depth: run / 3, low: .RunOut(run), high: .Open)?.solid
    let b = post.gripped(on: side.skin, length: 2 * side.length, pattern: .Straight, low: .Open, high: .Open)?.solid
    let c = post.gripped(on: side.skin, length: (side.length + side.length) / 4 - run, pattern: .Diamond(lean))?.solid
    design(parts: [part("a", a)?, part("b", b)?, part("c", c)?])
}
"#,
    );
    let model = replays(
        &source,
        &[
            &[("lean", "30deg", Formula::degrees(30.))],
            &[
                ("pitch", "3.5mm", Formula::mm(3.5)),
                ("run", "1mm", Formula::mm(1.)),
            ],
        ],
    );
    let grips: Vec<_> = details(&model)
        .into_iter()
        .map(|detail| match detail {
            SurfaceDetail::Grip { on, grip } => {
                assert_eq!(on.reach, SkinReach::Whole);
                assert!(matches!(grip.length, AlongSkin::OfSkin { .. }));
                (&grip.lean, &grip.low, &grip.high)
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(matches!(
        grips[..],
        [
            (GripLean::Diagonal(_), GripStop::RunOut(_), GripStop::Open),
            (GripLean::Straight, GripStop::Open, GripStop::Open),
            (
                GripLean::Diamond(_),
                GripStop::RunOut(_),
                GripStop::RunOut(_)
            ),
        ]
    ));

    let first = model.rebuild().unwrap();
    let edited = model
        .with_parameter(&key("pitch"), Formula::mm(2.5))
        .unwrap();
    let (again, _) = edited.rebuild_from(&first).unwrap();
    let solid = |own: &Rebuilt, name| {
        let part = own.part(&key(name)).unwrap();
        std::sync::Arc::clone(&part.bodies().next().unwrap().solid)
    };
    for (name, is_kept) in [("a", false), ("b", true), ("c", true)] {
        let kept = std::sync::Arc::ptr_eq(&solid(&first, name), &solid(&again, name));
        assert_eq!(kept, is_kept, "{name}");
    }
}

/// Rows from loops, with a count of rows and columns
fn lit(rows: usize, columns: usize, head: &str, height: &str) -> Source {
    source(&format!(
        r#"
input wall: Length = 3mm in 2.8mm..=4mm
input relief: Length = 1.5mm in 1mm..=2mm
{head}
fn build() -> Result<Design> {{
    let hollow = cylinder(radius: 15mm, height: 30mm, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 15mm - wall, height: 40mm, at: (0mm, 0mm, 2mm))?)?
    let around = hollow.whole_skin_at(at: (-15mm, 0mm, 12mm), up: Z)?
    let rows = for r in 0..{rows} {{
        let up = 1 - (r + 0.5) / {rows}
        for c in 0..{columns} {{ {height} }}
    }}
    let lit = hollow.engraved_texture(height_map(rows)?, on: around.skin, span: .Around(1), height: around.length - 10mm, relief, cell: 1mm, fade: 2mm)?
    design(parts: [part("part", lit.solid)?])
}}
fn depth(turn: Angle, up: Number) -> Number {{ 0.5 + 0.3 * sin(4 * turn - 720deg * up) + 0.15 * cos(turn) * sin(180deg * up) }}
"#
    ))
}

#[test]
fn a_picture_from_nested_loops_stays_numbers() {
    let height = "1 - depth(turn: 360deg * (c + 0.5) / 180, up: up)";
    let source = lit(200, 180, "", height);
    let model = replays(
        &source,
        &[
            &[("wall", "3.5mm", Formula::mm(3.5))],
            &[("relief", "1.2mm", Formula::mm(1.2))],
        ],
    );
    let [SurfaceDetail::Texture { map, texture, .. }] = details(&model)[..] else {
        panic!("{:?}", details(&model))
    };
    let HeightRows::Fixed(map) = map.rows() else {
        panic!("expected numbers")
    };
    assert_eq!((map.rows(), map.columns()), (200, 180));
    assert!(matches!(texture.span, TextureReach::Around(_)));
    let AlongSkin::OfSkin { plus, .. } = &texture.height else {
        panic!("{:?}", texture.height)
    };
    let plus = model.parameters().value_of(plus).unwrap();
    assert_eq!(plus.value, -10.);
}

#[test]
fn a_picture_that_an_input_changes_keeps_its_formulas() {
    let head = "input dark: Number = 0.4 in 0.1..=0.8";
    let source = lit(4, 6, head, "dark * (c % 2) + (1 - dark) * up");
    let model = replays(&source, &[&[("dark", "0.7", Formula::number(0.7))]]);
    let [SurfaceDetail::Texture { map, .. }] = details(&model)[..] else {
        panic!("{:?}", details(&model))
    };
    assert!(matches!(map.rows(), HeightRows::Driven(rows, _) if rows.len() == 4));
}

#[test]
fn a_picture_that_a_switch_chooses() {
    for rows in [
        "if flag { [[0.1, 0.9], [0.4, 0.2]] } else { [[0.3, 0.6], [0.9, 0.1]] }",
        "for r in 0..2 { for c in 0..2 { base[(r + c) % 2] } }",
    ] {
        let source = source(&format!(
            r#"
input flag: Bool = false
input wide: Length = 8mm in 6mm..=9mm
fn build() -> Result<Design> {{
    let post = cylinder(radius: 10mm, height: 20mm, at: (0mm, 0mm, 0mm))?
    let base = if flag {{ [0.1, 0.9] }} else {{ [0.3, 0.6] }}
    let rows = {rows}
    let made = post.raised_texture(height_map(rows)?, on: post.skin_at(at: (0mm, -10mm, 10mm), up: Z)?, span: .Width(wide), height: rows.len() * 4mm, cell: 1mm)?
    let mark = cylinder(radius: 2mm + 1mm * base[0], height: 3mm, at: (0mm, 0mm, 0mm))?
    design(parts: [part("post", made.solid)?, part("mark", mark)?])
}}
"#
        ));
        let model = replays(&source, &[&[("wide", "7mm", Formula::mm(7.))]]);
        let chosen = model
            .with_choice(&key("flag"), "true")
            .unwrap()
            .rebuild()
            .unwrap();
        let edits = [("flag", "true", Formula::number(1.))];
        let design = run(&source, &edits);
        same(&chosen, &design);
        let mark = |own: &Rebuilt| {
            let part = own.part(&key("mark")).unwrap();
            part.bodies().next().unwrap().solid.volume()
        };
        assert!(mark(&chosen) < mark(&model.rebuild().unwrap()) - 1.);
    }
}

#[test]
fn a_picture_too_large_for_formulas_is_told() {
    let head = "input dark: Number = 0.4 in 0.1..=0.8";
    let lost = omissions(&lit(400, 200, head, "dark * (c % 2) + (1 - dark) * up"));
    assert!(
        lost.iter()
            .any(|own| own.outcome == Outcome::Unsupported && own.why.contains("for r in 0..400")),
        "{lost:#?}"
    );

    let source = lit(
        100,
        100,
        "let dark = 0.4",
        "dark * (c % 2) + (1 - dark) * up",
    );
    let partial = captured(&source).unwrap().into_complete().unwrap_err();
    let [own] = partial.omissions() else {
        panic!("{:#?}", partial.omissions())
    };
    assert_eq!(own.outcome, Outcome::Fixed);
    assert!(own.why.contains("10000 numbers"), "{}", own.why);
    let model = partial.into_partial_model();
    same(&model.rebuild().unwrap(), &run(&source, &[]));
}

#[test]
fn every_choice_of_a_texture() {
    let source = source(
        r#"
input tall: Length = 8mm in 6mm..=9mm
input copies: Int = 3 in 2..=5
input rise: Length = 0.8mm in 0.5mm..=1mm
fn build() -> Result<Design> {
    let post = cylinder(radius: 10mm, height: 20mm, at: (0mm, 0mm, 0mm))?
    let place = post.skin_at(at: (0mm, -10mm, 10mm), up: Z)?
    let side = post.whole_skin_at(at: (0mm, -10mm, 10mm), up: Z)?
    let steps = [[1, 5, 2], [4, 3, 9]]
    let a = post.raised_texture(stretched_height_map(steps)?, on: place, span: .Width(tall * 2), height: tall, relief: rise, cell: 1mm, most_triangles: 50000)?.solid
    let b = post.engraved_texture(height_map([[0.2, 0.9], [0.4, 0.1]])?, on: side.skin, span: .Around(copies), height: side.length, relief: rise, cell: 1mm, open: .Both)?.solid
    let c = post.engraved_texture(height_map(waves(6))?, on: place, span: .Width(tall), height: tall, cell: rise)?.solid
    design(parts: [part("a", a)?, part("b", b)?, part("c", c)?])
}
fn waves(count: Int) -> List<List<Number>> {
    for r in 0..count { for c in 0..=count { (0.5 + 0.4 * sin(60deg * r) * cos(45deg * c)).clamp(low: 0, high: 1) } }
}
"#,
    );
    let model = replays(
        &source,
        &[
            &[("tall", "7mm", Formula::mm(7.))],
            &[("rise", "0.6mm", Formula::mm(0.6))],
        ],
    );
    let sides: Vec<_> = details(&model)
        .into_iter()
        .map(|detail| match detail {
            SurfaceDetail::Texture { side, .. } => *side,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        sides,
        [
            TextureSide::Raised,
            TextureSide::Engraved(TextureOpen::Both),
            TextureSide::Engraved(TextureOpen::None),
        ]
    );
    let more = model
        .with_parameter(&key("copies"), Formula::number(4.))
        .unwrap()
        .rebuild()
        .unwrap();
    let edits = [("copies", "4", Formula::number(4.))];
    same(&more, &run(&source, &edits));
}

/// How many cuts are on top of the details of a part, and how many details there are
fn under_cuts(model: &ParametricModel) -> (usize, usize) {
    let body = model.parts()[0].wave2e_body().unwrap();
    let (solid,) = body.first.as_surface_solid().unwrap();
    let mut solid = &**solid;
    let mut cuts = 0;
    let own = loop {
        solid = match solid {
            SurfaceSolid::Boolean { base, .. } => {
                cuts += 1;
                base
            }
            SurfaceSolid::Curved(own) => {
                let CurvedSolid::Tools(list) = &**own else {
                    panic!("{own:?}")
                };
                cuts += list.tools().len();
                list.base()
            }
            SurfaceSolid::Body(own) => break own,
            other => panic!("{other:?}"),
        };
    };
    let is_detail = own.then.iter().filter(|(_, op)| op.as_detail().is_some());
    (cuts, is_detail.count())
}

#[test]
fn inlays_around_a_ring_under_grooves() {
    let source = source(
        r#"
input deep: Length = 0.6mm in 0.4mm..=1mm
input outer: Length = 20mm in 19mm..=22mm
fn build() -> Result<Design> {
    let ring = cylinder(radius: outer, height: 20mm, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 15mm, height: 30mm, at: (0mm, 0mm, -5mm))?)?
    let marked = for i in 0..6 with body = ring {
        let mark = rectangle(width: 0.8mm, height: 5mm, at: (0mm, 14mm))?
        let drawing = if i % 3 == 0 { for stroke in strokes()? with all = mark.drawing() { all.join(stroke)? } } else { mark }
        let turn = 60deg * i
        let out = direction(toward: (cos(turn) * 1mm, sin(turn) * 1mm, 0mm))?
        body.inlaid_along(drawing, from: plane(at: (40mm * cos(turn), 40mm * sin(turn), 0mm), facing: out)?, depth: deep)?.body
    }
    let groove = box(width: 2mm, depth: 1mm, height: 4mm, center: (outer, 0mm, 5mm))?
    let grooves = for i in 0..12 { groove.moved(turn(30deg * i, around: Z))? }
    design(parts: [part("part", marked.cut_all(grooves)?)?])
}
fn strokes() -> Result<List<Drawing>> {
    let lines = for k in 0..3 { rectangle(width: 3mm, height: 0.8mm, at: (0mm, 8mm + 1.6mm * k))?.drawing() }
    Ok(lines)
}
"#,
    );
    let model = replays(
        &source,
        &[
            &[("deep", "0.8mm", Formula::mm(0.8))],
            &[("outer", "21mm", Formula::mm(21.))],
        ],
    );
    assert_eq!(under_cuts(&model), (12, 6));
}

#[test]
fn both_pieces_of_an_inlay() {
    for (fit, is_wanted) in [
        (
            "",
            (|hold| matches!(hold, InlayHold::Bonded)) as fn(&InlayHold<Formula>) -> bool,
        ),
        (", fit: .Lip(width: deep / 3, below: deep / 2)", |hold| {
            matches!(hold, InlayHold::Lip { .. })
        }),
        (", fit: .Gap(deep / 10)", |hold| {
            matches!(hold, InlayHold::Gap(_))
        }),
    ] {
        let source = source(&format!(
            r#"
input deep: Length = 1.5mm in 1mm..=2mm
fn build() -> Result<Design> {{
    let plate = rectangle(width: 30mm, height: 20mm)?.extrude(5mm)?
    let shape = circle(radius: 4mm)?.drawing().cut(rectangle(width: 2mm, height: 2mm)?.drawing())?
    let made = plate.inlaid(shape, on: plate.skin_at(at: (3mm, 2mm, 5mm), up: Y)?, depth: deep{fit})?
    design(parts: [
        part("body", made.body)?,
        part("piece", made.inlay)?,
    ])
}}
"#
        ));
        let model = replays(&source, &[&[("deep", "1.2mm", Formula::mm(1.2))]]);
        let pieces: Vec<_> = details(&model)
            .into_iter()
            .map(|detail| match detail {
                SurfaceDetail::Inlay { hold, piece, .. } => {
                    assert!(is_wanted(hold), "{hold:?}");
                    *piece
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(pieces, [InlayPiece::Body, InlayPiece::Inlay]);
    }
}

#[test]
fn an_inlay_of_two_bodies_in_one_part() {
    let source = source(
        r#"
input deep: Length = 1.5mm in 1mm..=2mm
fn build() -> Result<Design> {
    let plate = rectangle(width: 30mm, height: 20mm)?.extrude(5mm)?
    let from = plane(at: (0mm, 0mm, 20mm), facing: Z)?
    let made = plate.inlaid_along(circle(radius: 4mm)?, from: from, depth: deep)?
    design(parts: [part_of_bodies("two", [body("plate", made.body)?, body("spot", made.inlay)?])?])
}
"#,
    );
    replays(&source, &[&[("deep", "1.8mm", Formula::mm(1.8))]]);
}

#[test]
fn drawings_that_fall_onto_a_part() {
    let source = source(
        r#"
input rise: Length = 1mm in 0.5mm..=2mm
input wide: Length = 9mm in 6mm..=10mm
fn build() -> Result<Design> {
    let log = cylinder_along(from: (-15mm, 0mm, 0mm), to: (15mm, 0mm, 0mm), radius: 10mm)?
    let from = plane(at: (0mm, 0mm, 12mm), facing: Z)?
    let bar = rectangle(width: 4mm, height: wide)?
    let raised = log.raised_along(bar, from: from, height: rise, stretch: 1.4)?.solid
    let both = raised.engraved_along(circle(radius: 2mm)?.moved((9mm, 0mm))?, from: from, depth: rise)?.solid
    design(parts: [part("log", both)?])
}
"#,
    );
    let model = replays(
        &source,
        &[
            &[("rise", "0.7mm", Formula::mm(0.7))],
            &[("wide", "7mm", Formula::mm(7.))],
        ],
    );
    let [
        SurfaceDetail::Along {
            side: first,
            by: wide,
            ..
        },
        SurfaceDetail::Along {
            side: other,
            by: usual,
            ..
        },
    ] = details(&model)[..]
    else {
        panic!("{:?}", details(&model))
    };
    assert_eq!([*first, *other], [DetailSide::Raised, DetailSide::Engraved]);
    assert_eq!(wide.stretch, Formula::number(1.4));
    assert_eq!(usual.stretch, Formula::number(1.25));
}

#[test]
fn a_skin_of_a_solid_that_is_no_step_of_the_part() {
    let source = source(
        r#"
input radius: Length = 10mm in 9mm..=12mm
fn build() -> Result<Design> {
    let post = cylinder(radius, height: 20mm, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 7mm, height: 30mm, at: (0mm, 0mm, -5mm))?)?
    let drilled = post.cut(cylinder_along(from: (0mm, -20mm, 10mm), to: (0mm, 20mm, 10mm), radius: 2mm)?)?
    let on = post.skin_at(at: (0mm, -radius, 10mm), up: Z)?
    let made = drilled.engraved(circle(radius: 5mm)?.drawing().cut(circle(radius: 3mm)?.drawing())?, on: on, depth: 0.5mm)?
        .pierced(circle(radius: 1mm)?, on: post.skin_at(at: (radius, 0mm, 5mm), up: Z)?)?
    design(parts: [part("post", made.cut(box(width: 4mm, depth: 4mm, height: 4mm, center: (8mm, 0mm, 20mm))?)?)?])
}
"#,
    );
    let model = replays(&source, &[&[("radius", "11mm", Formula::mm(11.))]]);
    let body = model.parts()[0].wave2e_body().unwrap();
    let (solid,) = body.first.as_surface_solid().unwrap();
    let SurfaceSolid::Boolean { base, .. } = &**solid else {
        panic!("{solid:?}")
    };
    let SurfaceSolid::Body(own) = &**base else {
        panic!("{base:?}")
    };
    let (detail,) = own.then[0].1.as_detail().unwrap();
    assert!(matches!(
        &**detail,
        SurfaceDetail::Drawn { on, .. } if matches!(on.of, SkinSource::Solid(_))
    ));
}

#[test]
fn choices_without_an_editable_form_are_told() {
    let lost = |body: &str| {
        omissions(&source(&format!(
            "\ninput size: Length = 5mm in 4mm..=6mm\ninput font: Font = \"inter.ttf\"\n\
             fn build() -> Result<Design> {{\n\
             let post = cylinder(radius: 10mm, height: 20mm, at: (0mm, 0mm, 0mm))?\n\
             let side = post.whole_skin_at(at: (0mm, -10mm, 10mm), up: Z)?\n\
             let made = {body}\n\
             design(parts: [part(\"post\", made)?])\n}}"
        )))
    };
    for body in [
        "post.raised(font.draw(\"AB\", size, letter_spacing: 1mm)?, on: side.skin, height: 0.5mm)?",
        "post.raised(circle(radius: 2mm)?.drawing().scaled(1.5)?, on: side.skin, height: 0.5mm)?",
        "post.gripped(on: post.skin_at(at: (0mm, -10mm, 10mm), up: Z)?, length: side.length / 2)?.solid",
        "post.gripped(on: side.skin, length: side.length * side.length / 40mm)?.solid",
    ] {
        let lost = lost(body);
        assert!(
            lost.iter().any(|own| own.why.contains("part(\"post\"")),
            "{body}: {lost:#?}"
        );
    }
}

fn model(name: &str, text: &str) -> Source {
    Source::new(name, text)
}

#[test]
fn ladder_picture_vase() {
    let source = model(
        "picture-vase.fcad",
        include_str!("../../../models/ladder/picture-vase.fcad"),
    );
    replays(&source, &[&[("wall", "3.4mm", Formula::mm(3.4))]]);
}

#[test]
fn ladder_scale_ring() {
    let source = model(
        "scale-ring.fcad",
        include_str!("../../../models/ladder/scale-ring.fcad"),
    );
    let model = replays(&source, &[&[("deep", "0.8mm", Formula::mm(0.8))]]);
    assert_eq!(under_cuts(&model), (72, 36));
}

/// The model without its name as an input and its questions to a nozzle, which are no geometry
#[test]
fn knob_with_a_fixed_name() {
    let text = include_str!("../../../models/knob.fcad").replace(
        "input name: Text = \"VOLUME\" in 1..=16",
        "let name = \"VOLUME\"",
    );
    let lines: Vec<_> = text
        .lines()
        .filter(|line| !line.contains("STANDARD_NOZZLE"))
        .collect();
    let source = model("knob.fcad", &lines.join("\n"));
    replays(&source, &[&[("size", "8mm", Formula::mm(8.))]]);
}

/// The model with straight lines in the place of its curves
#[test]
fn vase_with_a_straight_side() {
    let text = include_str!("../../../models/vase.fcad");
    let curve = text.find("        .curve(").unwrap();
    let end = text.find("        .line(to: (0mm, height))?").unwrap();
    let text = format!(
        "{}        .line(to: (rim * belly, height))?\n{}",
        &text[..curve],
        &text[end..]
    )
    .replace("0.001mm), up: Z)", "height / 2), up: Z)")
    .replace(
        "(0mm, -foot * width / 2, height / 2)",
        "(0mm, -(foot + rim) * width / 4, height / 2)",
    )
    .replace("let neck = 0.62\n", "")
    .replace("input cell: Length = 0.4mm", "input cell: Length = 1mm");
    let source = model("vase.fcad", &text);
    replays(&source, &[&[("relief", "1.2mm", Formula::mm(1.2))]]);
}
