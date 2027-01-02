//! A design of several parts says that nobody checked how they go together, and the pages show how to

#[path = "shared/folder.rs"]
mod folder;

use folder::{Folder, assert_has};
use serde_json::Value;

const START: &str = "with no `assembly_order`: FerusCAD checked the parts in their final places, not whether they can be put there.";

/// A block in a housing with a floor, a back and a roof, and whatever else the design asks for
fn model(parts: &str, rest: &str) -> String {
    format!(
        r#"//! A block in a housing

/// Along x
input width: Length = 20mm in 10mm..=30mm

fn build() -> Result<Design> {{
    let slab = box(width, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let shell = box(width: 60mm, depth: 40mm, height: 34mm, center: (0mm, 0mm, 14mm))?
    let room = box(width: 70mm, depth: 40mm, height: 26mm, center: (0mm, -4mm, 13mm))?
    let _housing = reference("housing", shell.cut(room)?)?
    let _wall = reference("wall", box(width: 60mm, depth: 4mm, height: 34mm, center: (0mm, 40mm, 14mm))?)?
    let _block = part("block", slab)?
    let _lid = part("lid", slab.moved(Z * 12mm)?)?
    design(parts: [{parts}]{rest})
}}
"#
    )
}

fn checked(folder: &Folder, file: &str) -> (i32, Value) {
    let (exit, text) = folder.told(&["check", file, "--json"]);
    (exit, serde_json::from_str(&text).expect("one JSON object"))
}

/// The notes about a missing order
fn told(result: &Value) -> Vec<&str> {
    let notes = result["report"]["notes"].as_array().expect("the notes");
    let texts = notes.iter().map(|own| own["text"].as_str().expect("text"));
    texts.filter(|own| own.contains("assembly_order")).collect()
}

#[test]
fn several_parts_without_an_order_are_told_in_text_and_json() {
    let models = [
        (
            "two.fcad",
            "_block, _lid",
            "this design has 2 printed parts with no",
        ),
        (
            "mount.fcad",
            "_block, _housing",
            "this design has 1 printed part and 1 reference part with no",
        ),
        (
            "all.fcad",
            "_block, _lid, _housing, _wall",
            "this design has 2 printed parts and 2 reference parts with no",
        ),
    ];
    let texts = models.map(|(file, parts, _)| (file, model(parts, "")));
    let files = texts.each_ref().map(|(file, text)| (*file, text.as_str()));
    let folder = Folder::new("discover-told", &files);
    for (file, _, counted) in models {
        let (exit, result) = checked(&folder, file);
        assert_eq!(exit, 0, "{result}");
        // nothing was checked, so it is no answer and changes no count
        assert_eq!(result["report"]["counts"]["warnings"], 0, "{result}");
        let [note] = told(&result)[..] else {
            panic!("{file}: {result}");
        };
        assert!(note.starts_with(counted), "{note}");
        assert_has(
            note,
            &[
                START,
                "insert_step(",
                "straight moves of rigid parts",
                "`check_fastener`",
                "room for hands",
            ],
        );

        let (_, text) = folder.told(&["check", file]);
        let mut lines = text.lines().skip_while(|own| !own.starts_with("note this"));
        assert_has(lines.next().expect("the note"), &[counted, START]);
        // right above the end of the report
        assert!(lines.next().is_some_and(|own| own.starts_with("digest ")));
    }
}

#[test]
fn a_scene_without_an_order_names_the_one_that_has_it() {
    let scenes = |order: &str| {
        let asked = format!(", requirements: match scene {{ .Closed => [{order}], _ => [] }}");
        let scene = "/// How it stands\ninput scene: Scene = .Open\nenum Scene { Open, Worn, Closed }\n\nfn build()";
        model("_block, _housing", &asked).replace("fn build()", scene)
    };
    let order = "assembly_order(base: [_housing], steps: [insert_step(_block, Y, 60mm)?])?";
    let folder = Folder::new(
        "discover-scene",
        &[
            ("scenes.fcad", &scenes(order)),
            ("none.fcad", &(scenes("") + "// assembly_order\n")),
        ],
    );
    let named = "The same model has one with `scene=Closed`, so check it with that too.";
    for given in [&[][..], &["scene=worn", "width=25mm"]] {
        let (exit, text) = folder.told(&[&["check", "scenes.fcad"], given].concat());
        assert_eq!(exit, 0, "{text}");
        assert_has(&text, &[START, named]);
        assert!(!text.contains("independent_parts"), "{text}");
    }
    let (_, result) = checked(&folder, "scenes.fcad");
    assert!(told(&result)[0].contains(named), "{result}");
    let (exit, text) = folder.told(&["check", "scenes.fcad", "scene=Closed"]);
    assert_eq!(exit, 0, "{text}");
    assert!(!text.contains(START), "{text}");
    // no scene has one
    let (_, text) = folder.told(&["check", "none.fcad"]);
    assert_has(&text, &[START, "add `assembly_order("]);
    assert!(!text.contains("The same model"), "{text}");
}

#[test]
fn one_part_or_a_design_with_an_order_is_told_nothing() {
    let order = |way: &str| {
        format!(
            ", requirements: [assembly_order(base: [_housing], steps: [insert_step(_block, {way}, 60mm)?])?]"
        )
    };
    let folder = Folder::new(
        "discover-quiet",
        &[
            ("one.fcad", &model("_block", "")),
            ("front.fcad", &model("_block, _housing", &order("Y"))),
            ("top.fcad", &model("_block, _housing", &order("-Z"))),
        ],
    );
    for (file, exits) in [("one.fcad", 0), ("front.fcad", 0), ("top.fcad", 1)] {
        let (exit, result) = checked(&folder, file);
        assert_eq!(exit, exits, "{result}");
        assert_eq!(told(&result), [""; 0], "{file}");
    }
    assert!(checked(&folder, "one.fcad").1["report"]["procedure_coverage"].is_object());
    assert!(
        !folder
            .told(&["check", "one.fcad"])
            .1
            .contains("procedure coverage:")
    );
    // the same places, and only the order knows that nobody gets there
    let (_, text) = folder.told(&["check", "top.fcad"]);
    assert_has(
        &text,
        &[
            "fails assembly-order:housing+block",
            "goes toward -z and meets housing",
        ],
    );
}

#[test]
fn a_design_that_fails_is_told_too() {
    let clash = model("_block, _lid", "").replace("Z * 12mm", "Z * 5mm");
    let folder = Folder::new("discover-fails", &[("clash.fcad", &clash)]);
    let (exit, result) = checked(&folder, "clash.fcad");
    assert_eq!(exit, 1, "{result}");
    assert_eq!(told(&result).len(), 1, "{result}");
}

#[test]
fn the_note_names_a_page_that_the_guide_has() {
    let folder = Folder::new("discover-page", &[("two.fcad", &model("_block, _lid", ""))]);
    let (_, result) = checked(&folder, "two.fcad");
    let note = told(&result)[0];
    let (_, rest) = note.split_once("`feruscad guide ").expect("a command");
    let (topic, _) = rest.split_once('`').expect("its end");
    let (exit, text) = folder.told(&["guide", topic]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["insert_step(", "Not in the order"]);
}

/// The one program behind this heading of a page
fn program<'a>(page: &'a str, file: &str) -> &'a str {
    let fence = format!("```fcad {file}\n");
    let (_, rest) = page.split_once(&fence).expect("the program");
    rest.split("```").next().expect("its end")
}

#[test]
fn the_programs_of_the_pages_need_their_way_in() {
    let motion = include_str!("../../../docs/motion.md");
    let recipes = include_str!("../../../docs/recipes.md");
    for (file, page, step, turned, says) in [
        (
            "insert.fcad",
            motion,
            "insert_step(insert, Y, 80mm)",
            "insert_step(insert, -Z, 80mm)",
            "insert goes toward -z and meets housing",
        ),
        (
            "dovetail.fcad",
            recipes,
            "insert_step(holder, Y, far)",
            "insert_step(holder, -Z, far)",
            "holder goes toward -z and meets cabinet",
        ),
    ] {
        let text = program(page, file);
        assert!(text.contains(step) && page.contains(turned), "{file}");
        let wrong = text.replace(step, turned);
        let folder = Folder::new(
            &format!("discover-{file}"),
            &[(file, text), ("wrong.fcad", &wrong)],
        );
        assert_eq!(folder.told(&["fmt", "--check", file]).0, 0, "{file}");
        let (exit, text) = folder.told(&["check", file, "--ends"]);
        assert_eq!(exit, 0, "{text}");
        assert!(!text.contains("warning:"), "{text}");
        let (exit, text) = folder.told(&["check", "wrong.fcad"]);
        assert_eq!(exit, 1, "{text}");
        assert_has(&text, &[says]);
    }
}

#[test]
fn a_part_held_by_arms_that_bend_fails_in_the_scene_with_the_arms_at_their_stop() {
    let text = program(include_str!("../../../docs/motion.md"), "held.fcad");
    let folder = Folder::new("discover-held", &[("held.fcad", text)]);
    assert_eq!(folder.told(&["fmt", "--check", "held.fcad"]).0, 0);
    let held = "holds play:plug/+z/at-most: 0.2mm (should be at most 0.5mm) toward +z, until it meets holder";
    let free =
        "fails play:plug/+z/at-most: 10mm (should be at most 0.5mm) toward +z, and then it is free";
    for (given, exits, says) in [
        (&[][..], 0, held),
        (&["arms=Spread"], 1, free),
        (&["bead=0.8mm"], 0, held),
        (&["bead=0.8mm", "arms=Spread"], 0, held),
    ] {
        let (exit, text) = folder.told(&[&["check", "held.fcad"], given].concat());
        assert_eq!(exit, exits, "{text}");
        assert_has(&text, &[says]);
        assert!(!text.contains("warning:"), "{text}");
    }

    let page = include_str!("../../../docs/motion.md");
    let stated = "part_play(plug, along: Z, at_most: 0.5mm, deeper_than: room + 0.2mm)?";
    assert!(page.contains(stated));
    let text = text.replace("part_play(plug, along: Z, at_most: 0.5mm)?", stated);
    let folder = Folder::new("discover-stated", &[("held.fcad", &text)]);
    let shallow = "which reaches at least 0.4mm into its way. The stop should reach more than 0.7mm, which is how far the parts can give";
    for (given, exits, says) in [(&[][..], 1, shallow), (&["bead=0.8mm"], 0, held)] {
        let (exit, text) = folder.told(&[&["check", "held.fcad"], given].concat());
        assert_eq!(exit, exits, "{text}");
        assert_has(&text, &[says]);
    }
}

#[test]
fn independent_parts_give_their_reason_in_place_of_the_note() {
    let apart = |reason: &str| {
        let own = format!(", requirements: [independent_parts({reason})?]");
        model("_block, _lid", &own)
    };
    let folder = Folder::new(
        "discover-apart",
        &[
            ("apart.fcad", &apart("\"spares on one plate\"")),
            ("empty.fcad", &apart("\" \"")),
            (
                "tested.fcad",
                &(apart("\"spares on one plate\"") + "\ntest \"spares\" {\n    holds\n}\n"),
            ),
        ],
    );
    let (exit, result) = checked(&folder, "apart.fcad");
    assert_eq!(exit, 0, "{result}");
    assert_eq!(told(&result), [""; 0], "{result}");
    let reason = "nobody looks at how the parts go together, as the model says that they never do: spares on one plate";
    let notes = result["report"]["notes"].as_array().expect("the notes");
    let found = notes.iter().filter(|own| own["text"] == reason).count();
    assert_eq!(found, 1, "{result}");
    let (_, text) = folder.told(&["check", "apart.fcad"]);
    assert_has(&text, &[reason]);
    // nothing was left out of the checks, so a test that wants all of them to hold still passes
    let (exit, text) = folder.told(&["test", "tested.fcad"]);
    assert_eq!(exit, 0, "{text}");
    let (exit, text) = folder.told(&["check", "empty.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["it needs a reason"]);
}

#[test]
fn a_step_goes_in_at_an_angle() {
    let order = |way: &str| {
        format!(
            ", requirements: [assembly_order(base: [_housing], steps: [insert_step(_block, {way}, 60mm)?])?]"
        )
    };
    let folder = Folder::new(
        "discover-angle",
        &[
            // from the front and a little from above, below the roof
            (
                "shallow.fcad",
                &model("_block, _housing", &order("Y.turned(-5deg, around: X)?")),
            ),
            (
                "steep.fcad",
                &model("_block, _housing", &order("Y.turned(-60deg, around: X)?")),
            ),
        ],
    );
    let (exit, text) = folder.told(&["check", "shallow.fcad"]);
    assert_eq!(exit, 0, "{text}");
    let (exit, text) = folder.told(&["check", "steep.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["meets housing"]);
}

/// The first section that the guide gives for these words
fn first_section(folder: &Folder, words: &[&str]) -> String {
    let (exit, text) = folder.told(&[&["guide"], words, &["--json"]].concat());
    assert_eq!(exit, 0, "{words:?}: {text}");
    let result: Value = serde_json::from_str(&text).expect("one JSON object");
    let section = &result["topics"][0]["sections"][0]["name"];
    section
        .as_str()
        .unwrap_or_else(|| panic!("{words:?}: {result}"))
        .to_owned()
}

#[test]
fn plain_words_lead_to_the_order_and_to_the_snap_recipe() {
    let folder = Folder::new("discover-words", &[]);
    for (words, wanted) in [
        ("insert a part from above", "motion.md#"),
        (
            "can this part be put in place",
            "motion.md#how-parts-go-together",
        ),
        ("snap clip", "recipes.md#a-lid-that-snaps-on-with-clips"),
    ] {
        let words: Vec<&str> = words.split(' ').collect();
        let first = first_section(&folder, &words);
        assert!(first.starts_with(wanted), "{words:?}: {first}");
    }
    // no function makes one, and the command says where to look
    for word in ["snap", "clip"] {
        let output = folder.run(&["calls", word]);
        let text = [output.stdout, output.stderr].concat();
        let text = String::from_utf8(text).expect("text");
        assert_has(&text, &["feruscad guide snap clip"]);
    }
}

#[test]
fn bracket_under_a_fixed_lip_reports_scope_independently_of_the_verdict() {
    let bracket = |travel: Option<u32>| {
        let rule = travel.map_or(String::new(), |distance| format!(", requirements: [assembly_order(base: [_housing], steps: [insert_step(_block, -Z, {distance}mm)?])?]"));
        model("_housing, _block, _wall", &rule)
            .replace(r#""housing""#, r#""lip""#)
            .replace(r#""block""#, r#""bracket""#)
    };
    let folder = Folder::new(
        "bracket-coverage",
        &[
            ("none.fcad", &bracket(None)),
            ("short.fcad", &bracket(Some(1))),
            ("full.fcad", &bracket(Some(50))),
        ],
    );
    for (file, exit, ordered, short) in [
        ("none.fcad", 0, false, false),
        ("short.fcad", 0, true, true),
        ("full.fcad", 1, true, false),
    ] {
        let (code, output) = folder.told(&["check", file, "--certify-motion", "--json"]);
        assert_eq!(code, exit, "{output}");
        let json: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(json["motion_certificates"], serde_json::json!([]));
        let scope = &json["report"]["procedure_coverage"];
        assert_eq!(
            scope,
            &serde_json::json!({
                "has_assembly_order": ordered,
                "ordered_parts": if ordered {vec!["bracket"]} else {vec![]},
                "base_parts": if ordered {vec!["lip"]} else {vec![]},
                "unlisted_parts": if ordered {vec!["wall"]} else {vec!["lip","bracket","wall"]},
                "short_stroke_steps": if short {vec!["bracket"]} else {vec![]},
                "has_removal_order":false,
                "motion_certificates_requested":0,
                "motion_certificates_verified":0,
            })
        );
    }
    let (_, text) = folder.told(&["check", "full.fcad", "--certify-motion"]);
    assert_has(
        &text,
        &[
            "fixed reference obstacle lip",
            "another approach direction",
            "0 requested, 0 verified",
        ],
    );
    assert!(!text.contains("Put bracket in before lip"));
}

#[test]
fn ordered_drivers_refuse_manual_exclusions() {
    let model = include_str!("../../lang/tests/ir_completeness/procedure.fcad");
    for (i, call) in ["insert_step_driven", "insert_step_threaded"]
        .iter()
        .enumerate()
    {
        let bad = model
            .lines()
            .map(|line| {
                if line.contains(call) {
                    line.replace("medium:", "without: [stop], medium:")
                } else {
                    line.into()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let folder = Folder::new(&format!("order-exclusions-{i}"), &[("wrong.fcad", &bad)]);
        let (exit, text) = folder.told(&["check", "wrong.fcad"]);
        assert_ne!(exit, 0);
        assert_has(&text, &["without", call]);
    }
}

#[test]
fn procedure_questions_lead_to_the_matching_model_section() {
    let folder = Folder::new("discover-procedure", &[]);
    let install = "motion.md#install-or-assemble-a-part-among-existing-ones";
    let removal = "recipes.md#take-apart-for-service-and-removal";
    for (query, expected) in [
        ("assembly", "motion.md#the-order-of-assembly"),
        ("clearance", "language.md#parts-that-go-together"),
        ("line_to_line", "feedback.md#line-to-line-fits-with-no-gap"),
        ("hole", "language.md#holes-bosses-and-slots"),
        ("screw", "hardware.md#a-screw-that-holds-two-parts"),
        ("design", "language.md#steps-that-can-fail"),
        ("solid", "surfaces.md#solids"),
        ("drive", "motion.md#parts-that-one-drive-moves"),
        ("install", "start.md#install"),
        ("install part", install),
        ("install a bracket", install),
        ("install feruscad", "install.md"),
        ("insertion", "motion.md#insertion-from-outside"),
        ("removal", removal),
        ("take apart", removal),
        (
            "service",
            "motion.md#service-order-and-how-to-remove-a-screw",
        ),
        ("driver swing", "motion.md#driven-screws-and-driver-swing"),
        (
            "hand clearance",
            "motion.md#hand-clearance-and-stepped-tools",
        ),
        ("tilt", "motion.md#tilt-and-multi-move-paths"),
    ] {
        let words: Vec<_> = query.split_whitespace().collect();
        assert_eq!(first_section(&folder, &words), expected, "{query}");
    }
}
