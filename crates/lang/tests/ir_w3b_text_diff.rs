//! Models with texts, fonts, drawing files and a `match` over parts, against fresh runs of their text.
use feruscad::Printer;
use feruscad_files::parametric::{Edit, Formula, Key, ParametricModel, Rebuilt, Status};
use feruscad_lang::{
    BuildOutcome, FileName, Job, capture,
    parametric::{Capture, lower_part_with_context, lower_with_context, part_key},
    source::Source,
};
use feruscad_units::Quantity;

const FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");
const FISH: &[u8] = include_bytes!("../../../models/ladder/given/fish.svg");
const OTHER_FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.otf");
const LEAF: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="24mm" height="16mm" viewBox="0 0 24 16"><path d="M6 8L12 4L18 8L12 12Z"/></svg>"#;

const NAMEPLATE: &str = include_str!("../../../models/nameplate.fcad");
const NAME_TAG: &str = include_str!("../../../models/ladder/name-tag.fcad");
const SENSORBOX: &str = include_str!("../../../models/sensorbox.fcad");
const FISH_JAR: &str = include_str!("../../../models/ladder/fish-jar.fcad");
const KNOB: &str = include_str!("../../../models/knob.fcad");
const LABEL: &str = include_str!("../../../models/label.fcad");

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn read(file: FileName<'_>) -> std::io::Result<Vec<u8>> {
    let (FileName::OfModel(name) | FileName::OfCaller(name)) = file;
    Ok(match name.rsplit('/').next().unwrap() {
        "Inter-Bold-subset.ttf" => FONT,
        "Inter-Bold-subset.otf" => OTHER_FONT,
        "fish.svg" => FISH,
        "leaf.svg" => LEAF,
        _ => return Err(std::io::ErrorKind::NotFound.into()),
    }
    .to_vec())
}

fn capture_of(text: &str) -> Capture {
    let source = Source::new("model.fcad", text);
    lower_with_context(&source, key("model"), &Printer::unmeasured(), &read).unwrap()
}

/// A model that lowers without any loss
pub fn complete(text: &str) -> ParametricModel {
    match capture_of(text) {
        Capture::Complete(_) => capture_of(text).into_complete().unwrap(),
        Capture::Partial(own) => panic!("{:#?}", own.omissions()),
    }
}

/// An edit as a caller writes it for a run
#[derive(Clone, Copy, Debug)]
enum Change {
    Size(&'static str, f64),
    Text(&'static str, &'static str),
    Choice(&'static str, &'static str),
    File(&'static str, &'static str),
}
use Change::{Choice, File, Size, Text};

impl Change {
    fn name(self) -> &'static str {
        let (Size(name, _) | Text(name, _) | Choice(name, _) | File(name, _)) = self;
        name
    }

    fn edit(self, model: &ParametricModel) -> Edit {
        let name = key(self.name());
        match self {
            Size(_, amount) => {
                let own = model.parameters().value(&name).unwrap();
                let own = Quantity::new(amount, own.dimension);
                Edit::Parameter(name, Formula::fixed(own))
            }
            Text(_, own) => Edit::Text(name, own.into()),
            Choice(_, own) => Edit::Choice(name, own.into()),
            File(_, own) => Edit::File(name, read(FileName::OfCaller(own)).unwrap().into()),
        }
    }

    fn written(self, model: &ParametricModel) -> String {
        match self {
            Size(name, amount) => {
                let own = model.parameters().value(&key(name)).unwrap();
                Quantity::new(amount, own.dimension).to_string()
            }
            Text(_, own) | Choice(_, own) | File(_, own) => own.into(),
        }
    }
}

/// Compares a model with a run of its text with the same inputs
fn compare(text: &str, model: &ParametricModel, changes: &[Change]) {
    compare_rebuilt(text, &model.rebuild().unwrap(), changes);
}

/// Compares the parts that a rebuild has with those of a run of its text
fn compare_rebuilt(text: &str, rebuilt: &Rebuilt, changes: &[Change]) {
    let model = rebuilt.model();
    let sizes: Vec<_> = changes
        .iter()
        .map(|own| (own.name().into(), own.written(model)))
        .collect();
    let mut run = capture::run(&Job {
        source: &Source::new("model.fcad", text),
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &read,
    })
    .unwrap();
    let result = run.take_result();
    let BuildOutcome::Design(design) = result else {
        panic!("{changes:?}: {result:?}");
    };
    for part in rebuilt.parts() {
        let name = &part.name;
        let mut originals = design.parts().iter();
        let original = originals.find(|own| key(own.name().as_str()) == *name);
        let original = original.unwrap();
        assert_eq!(part.body_count(), original.bodies().len(), "{changes:?}");
        for (body, original) in part.bodies().zip(original.bodies()) {
            let (a, b) = (body.solid.as_ref(), original.solid().kernel());
            let (ap, bp) = (a.volume_props(), b.volume_props());
            let (ab, bb) = (a.bounds(), b.bounds());
            assert!(
                (ap.volume - bp.volume).abs() <= 1e-6 * bp.volume.max(1.),
                "{changes:?} {name}: {} vs {}",
                ap.volume,
                bp.volume
            );
            assert!(
                ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6,
                "{changes:?} {name}: {ab:?} vs {bb:?}"
            );
            assert!(
                ap.center.distance_to(bp.center) < 1e-5,
                "{changes:?} {name}"
            );
            // an inward thread ridge has the same shape in the model, but it is a loft there and
            // has more faces
            if name.as_str() != "lid" {
                assert_eq!(
                    a.topology().unwrap().faces().len(),
                    b.topology().unwrap().faces().len(),
                    "{changes:?} {name}"
                );
            }
        }
    }
    for placed in rebuilt.placed() {
        let original = design.parts().iter();
        let mut original = original.filter(|own| key(own.name().as_str()) == placed.name);
        let wanted = original.next().unwrap().placed_solid().unwrap();
        let wanted = wanted.kernel().bounds();
        let part = &rebuilt.parts()[placed.part];
        let bodies = part.bodies().map(|own| own.solid.moved(placed.place.map()));
        let bounds = bodies.map(|own| own.unwrap().bounds());
        let made = bounds.reduce(|a, b| a.join(b)).unwrap();
        assert!(
            made.low.distance_to(wanted.low) < 1e-6 && made.high.distance_to(wanted.high) < 1e-6,
            "{changes:?} {}: {made:?} vs {wanted:?}",
            placed.name
        );
    }
    for (own, status) in model.requirements() {
        assert_eq!(*status, Status::Measured, "{changes:?} {}", own.reason);
    }
}

type Via<'a> = &'a dyn Fn(ParametricModel) -> ParametricModel;

/// Compares a model as it is, and after each set of edits
fn follow(text: &str, model: ParametricModel, edits: &[&[Change]], via: Via<'_>) {
    let model = via(model);
    let before = model.rebuild().unwrap();
    compare_rebuilt(text, &before, &[]);
    let names = |own: &Rebuilt| -> Vec<_> { own.parts().iter().map(|p| p.name.clone()).collect() };
    for changes in edits {
        let all: Vec<_> = changes.iter().map(|own| own.edit(&model)).collect();
        let next = via(model.with_edits(&all).unwrap());
        let after = next.rebuild().unwrap();
        assert_eq!(names(&after), names(&before));
        compare_rebuilt(text, &after, changes);
        let (after, _) = next.rebuild_from(&before).unwrap();
        compare_rebuilt(text, &after, changes);
    }
}

/// A plate with raised, engraved or inlaid letters
pub fn nameplate(via: Via<'_>) {
    let edits: &[&[Change]] = &[
        &[Text("text", "FERUSCAD")],
        &[Choice("lettering", "Engraved")],
        &[Choice("lettering", "Inlaid")],
        &[
            Choice("lettering", "Inlaid"),
            Text("text", "Hello"),
            Size("size", 20.),
            Size("relief", 1.2),
        ],
    ];
    follow(NAMEPLATE, complete(NAMEPLATE), edits, via);
}

/// A tag whose letters have an exact height
pub fn name_tag(via: Via<'_>) {
    follow(
        NAME_TAG,
        complete(NAME_TAG),
        &[&[Text("words", "AB 1")]],
        via,
    );
}

/// A box with letters, posts, slots, screws and a notch
pub fn sensorbox(via: Via<'_>) {
    let edits: &[&[Change]] = &[
        &[Text("label", "HI"), Size("depth", 64.)],
        &[
            Size("width", 90.),
            Size("wall", 3.),
            Size("screw", 3.),
            Size("vents", 5.),
        ],
    ];
    follow(SENSORBOX, complete(SENSORBOX), edits, via);
}

/// A jar with a drawing file on its belly
pub fn fish_jar(via: Via<'_>) {
    let edits: &[&[Change]] = &[&[Size("raise", 1.4)], &[File("drawing", "leaf.svg")]];
    follow(FISH_JAR, complete(FISH_JAR), edits, via);
}

/// Two signs, one behind the other
pub fn labels(via: Via<'_>) {
    let edits: &[&[Change]] = &[&[Text("text", "FERUSCAD")], &[Size("size", 16.)]];
    follow(LABEL, complete(LABEL), edits, via);
}

/// A knob with a name around its foot
pub fn knob(via: Via<'_>) {
    let edits: &[&[Change]] = &[
        &[Text("name", "TONE")],
        &[Text("name", "GAIN 2"), Size("size", 8.)],
        &[Text("name", "TAB"), File("font", "Inter-Bold-subset.otf")],
    ];
    follow(KNOB, complete(KNOB), edits, via);
}

#[test]
fn nameplate_follows_text_size_and_lettering() {
    nameplate(&|own| own);
}

#[test]
fn name_tag_follows_its_words() {
    name_tag(&|own| own);
}

#[test]
fn sensorbox_follows_label_and_sizes() {
    sensorbox(&|own| own);
}

#[test]
fn fish_jar_follows_its_drawing() {
    fish_jar(&|own| own);
}

#[test]
fn knob_follows_its_name() {
    knob(&|model| model);
}

#[test]
fn labels_follow_their_text() {
    labels(&|own| own);
}

/// The inputs of the short models below
const INPUTS: &str = r#"//! Letters
enum Style { Round, Square }
/// The words
input text: Text = "AB" in 1..=12
/// The size of the letters
input size: Length = 10mm in 5mm..=20mm
/// How deep they are
input deep: Length = 1mm in 0.5mm..=2mm
/// The outline
input style: Style = .Round
/// The letters
input font: Font = "Inter-Bold-subset.ttf"
"#;

fn short(body: &str) -> String {
    format!("{INPUTS}fn build() -> Result<Design> {{\n{body}\n}}\n")
}

fn follow_short(body: &str, edits: &[&[Change]]) {
    let text = short(body);
    follow(&text, complete(&text), edits, &|own| own);
}

#[test]
fn a_joined_stroke_follows_the_bounds_of_its_words() {
    follow_short(
        r#"    let words = font.draw(text, size)?
    let line = rectangle(width: words.bounds().width, height: 1mm, at: (words.bounds().width / 2, -1mm))?.drawing()
    let all = words.join(line)?
    let plate = rectangle(width: 150mm, height: all.bounds().height + 4mm)?.extrude(2mm)?
    design(parts: [part("sign", plate.join(all.extrude(2mm + deep)?)?)?])"#,
        &[
            &[Text("text", "ABC")],
            &[Size("size", 7.), Size("deep", 2.)],
        ],
    );
}

#[test]
fn letters_follow_round_faces() {
    follow_short(
        r#"    let words = font.draw(text, size, align: .Center)?.centered()?
    let ball = sphere(radius: 40mm, center: (0mm, 0mm, 0mm))?
    let hole = cylinder(radius: 37mm, height: 30mm, at: (0mm, 0mm, 0mm))?
    let tube = cylinder(radius: 40mm, height: 30mm, at: (0mm, 0mm, 0mm))?.cut(hole)?
    design(parts: [
        part("ball", ball.engraved(words, on: ball.skin_at(at: (0mm, -40mm, 0mm), up: Z)?, depth: deep)?)?,
        part("tube", tube.pierced(words, on: tube.skin_at(at: (0mm, -40mm, 15mm), up: Z)?)?, place: (90mm, 0mm, 0mm))?,
    ])"#,
        &[
            &[Text("text", "HI")],
            &[File("font", "Inter-Bold-subset.otf"), Size("deep", 1.5)],
        ],
    );
}

/// What a run of the text says about letters that the nozzle cannot draw
fn is_refused(text: &str, changes: &[(String, String)]) -> bool {
    let mut run = capture::run(&Job {
        source: &Source::new("model.fcad", text),
        sizes: changes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &read,
    })
    .unwrap();
    match run.take_result() {
        BuildOutcome::Design(_) => false,
        BuildOutcome::Refused(_) => true,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_nozzle_looks_at_changed_letters_again() {
    let text = short(
        r#"    let words = font.draw(text, size)?.centered()?
    STANDARD_NOZZLE.check_drawing(words)?
    design(parts: [part("sign", box(width: 90mm, depth: 30mm, height: 3mm, center: (0mm, 0mm, 0mm))?)?])"#,
    );
    let model = complete(&text).rebuild().unwrap().model().clone();
    let status = |own: &ParametricModel| {
        let checks = own.requirements();
        let mut checks = checks.filter(|(own, _)| own.reason.contains("check_drawing"));
        let (_, status) = checks.next().unwrap();
        assert!(checks.next().is_none());
        status.clone()
    };
    assert_eq!(status(&model), Status::Measured);
    for (change, is_drawn) in [
        (Text("text", "HAB"), true),
        (Size("size", 5.), false),
        (Size("size", 14.), true),
        (File("font", "Inter-Bold-subset.otf"), true),
    ] {
        let edited = model.with_edits(&[change.edit(&model)]).unwrap();
        assert!(
            matches!(
                status(&edited),
                Status::Invalidated {
                    held_before: true,
                    ..
                }
            ),
            "{change:?}"
        );
        let rebuilt = edited.rebuild().unwrap();
        let now = status(rebuilt.model());
        assert_eq!(now == Status::Measured, is_drawn, "{change:?}: {now:?}");
        assert_eq!(
            matches!(now, Status::Failed { .. }),
            !is_drawn,
            "{change:?}"
        );
        let sizes = [(change.name().into(), change.written(&edited))];
        assert_eq!(is_refused(&text, &sizes), !is_drawn, "{change:?}");
    }
}

#[test]
fn each_arm_of_a_match_keeps_its_own_settings() {
    let text = short(
        r#"    let words = font.draw(text, size, align: .Center)?.centered()?
    let wide = words.bounds().width + 4mm
    let sign = match style {
        .Round => part("sign", cylinder(radius: wide / 2, height: 3mm, at: (0mm, 0mm, 0mm))?, brim: .Off)?,
        .Square => part("sign", rectangle(width: wide, height: 20mm)?.extrude(3mm)?.cut(words.extrude(deep)?)?, supports: .Everywhere)?,
    }
    let bar = part("bar", rectangle(width: wide, height: 5mm)?.extrude(deep)?, place: (0mm, 40mm, 0mm))?
    ensure(wide < 60mm, "too wide")?
    design(parts: [sign, bar])"#,
    );
    let model = complete(&text);
    let square = model.with_choice(&key("style"), "Square").unwrap();
    let supports = |own: &ParametricModel| {
        let print = own.parts()[0].print_settings.as_ref();
        print.and_then(|own| own.supports)
    };
    assert_eq!(supports(&model), None);
    assert!(supports(&square).is_some());
    let edits: &[&[Change]] = &[
        &[Choice("style", "Square")],
        &[Choice("style", "Square"), Text("text", "ABBA")],
        &[Text("text", "ABBA")],
    ];
    follow(&text, model.clone(), edits, &|own| own);

    // letters that do not fit the plate any more break the rule of the model
    let long = model.with_text(&key("text"), "ABABABABABAB").unwrap();
    let long = long.rebuild();
    let is_kept = long.is_ok_and(|own| {
        let mut all = own.model().requirements();
        all.all(|(_, status)| *status == Status::Measured)
    });
    assert!(!is_kept);
}

#[test]
fn what_a_text_cannot_drive_is_reported() {
    for (line, solid) in [
        (
            r#"if text == "AB" { 2mm } else { 3mm }"#,
            "words.extrude(more)?",
        ),
        ("1mm", r#"font.draw("No. {text}", size)?.extrude(more)?"#),
        ("1mm", "words.turned(5deg)?.extrude(more)?"),
    ] {
        let text = short(&format!(
            r#"    let words = font.draw(text, size)?
    let more = {line}
    design(parts: [part("kept", words.extrude(deep)?)?, part("lost", {solid})?])"#
        ));
        let Capture::Partial(own) = capture_of(&text) else {
            panic!("{solid} is complete");
        };
        let mut losses = own.omissions().iter();
        assert!(losses.any(|own| own.outcome.is_loss()), "{solid}");
        let model = own.into_partial_model();
        assert_eq!(model.parts().len(), 1, "{solid}");
        compare(&text, &model, &[]);
    }
}

#[test]
fn one_part_keeps_the_inputs_that_it_needs() {
    for (text, part, change) in [
        (NAMEPLATE, "plate", Choice("lettering", "Inlaid")),
        (LABEL, "label-raised", Text("text", "AB")),
        (SENSORBOX, "box", Text("label", "HI")),
        (FISH_JAR, "jar", Size("raise", 1.2)),
    ] {
        let source = Source::new("model.fcad", text);
        let printer = Printer::unmeasured();
        let own = lower_part_with_context(&source, key("model"), key(part), &printer, &read);
        let model = match own.unwrap() {
            Capture::Complete(own) => own,
            Capture::Partial(own) => own.into_partial_model(),
        };
        assert_eq!(model.parts().len(), 1, "{part}");
        compare(text, &model, &[]);
        let next = model.with_edits(&[change.edit(&model)]).unwrap();
        compare(text, &next, &[change]);
    }
}
