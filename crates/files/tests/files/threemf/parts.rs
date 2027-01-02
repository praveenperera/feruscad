//! Objects that go onto another plate with all that the file says about them

use std::time::Duration;

use feruscad_files::{
    BodyFilament, PartsError, PrintSetting, SlotFilament, ThreeMfPrint, read_threemf_parts,
};
use feruscad_kernel::Budget;

use super::*;

const PLAIN: &str = r#"<object id="1" name="clip">"#;

fn parts_of(files: &[(&str, &str)], wanted: Option<&str>) -> Result<Vec<ThreeMfPrint>, PartsError> {
    read_threemf_parts(&archive(files), "file", wanted)
}

/// The only part of a file with this model and config
fn part(model: &str, config: &str) -> ThreeMfPrint {
    let config = format!("<config>{config}</config>");
    let mut all = parts_of(&[(MAIN, model), (CONFIG, &config)], None).unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

/// What a file would lose, with the name of the part if it is about one
fn lost(files: &[(&str, &str)]) -> (Option<String>, Vec<String>) {
    match parts_of(files, None) {
        Err(PartsError::Lost { object, losses }) => (object, losses.lines()),
        other => panic!("{other:?}"),
    }
}

/// The only thing that the part "clip" of a model would lose
fn lost_of_clip(model: &str, config: &str) -> String {
    let config = format!("<config>{config}</config>");
    let (object, lines) = lost(&[(MAIN, model), (CONFIG, &config)]);
    assert_eq!(object.as_deref(), Some("clip"), "{lines:?}");
    let [line] = &lines[..] else {
        panic!("{lines:?}")
    };
    line.clone()
}

/// A model with one brick, whose object may have more attributes
fn clip(object: &str) -> String {
    let brick = brick(1.0, 1.0, 1.0);
    model(&format!("{object}{brick}</object>"), ONE)
}

/// Two colors with names, and one brick whose triangles get these attributes, the last ones again
/// and again
fn painted(object: &str, triangles: &[&str]) -> String {
    let mut brick = brick(1.0, 1.0, 1.0);
    let mut of = triangles.iter();
    let mut last = "";
    brick = brick
        .split("<triangle ")
        .enumerate()
        .map(|(i, text)| match i {
            0 => text.to_owned(),
            _ => {
                last = of.next().unwrap_or(&last);
                format!("<triangle {last} {text}")
            }
        })
        .collect();
    let list = concat!(
        r##"<basematerials id="5"><base name="Matte" displaycolor="#FF0000"/>"##,
        r##"<base name="Silk" displaycolor="#FF0000"/>"##,
        r##"<base name="" displaycolor="#00FF00"/></basematerials>"##
    );
    model(&format!("{list}{object}{brick}</object>"), ONE)
}

fn slot(n: u8) -> String {
    format!(r#"<object id="1"><metadata key="extruder" value="{n}"/></object>"#)
}

fn filament(slot: u8, name: Option<&str>, color: Option<Color>) -> SlotFilament {
    SlotFilament {
        slot: slot.try_into().unwrap(),
        name: name.map(str::to_owned),
        color,
    }
}

#[test]
fn settings_and_filaments_come_with_their_part() {
    let config = r#"<object id="1"><metadata key="extruder" value="2"/>
        <metadata key="wall_loops" value="5"/><metadata key="brim_type" value="auto_brim"/></object>"#;
    let made = part(&painted(PLAIN, &[r#"pid="5" p1="1""#]), config);
    assert_eq!(made.name, "clip");
    let settings: Vec<_> = made.settings.iter().map(|(k, v)| (*k, &**v)).collect();
    assert_eq!(
        settings,
        [
            (PrintSetting::WallLoops, "5"),
            (PrintSetting::BrimType, "auto_brim")
        ]
    );
    let own = filament(2, Some("Silk"), Some(RED));
    assert_eq!(made.bodies[0].filament, BodyFilament::One(own));
    assert_eq!(made.bodies[0].mesh.mesh().triangles().len(), 12);

    let plain = part(&clip(PLAIN), "");
    assert_eq!(plain.bodies[0].filament, BodyFilament::Unnamed);
    // the color of a filament may be missing, and nothing takes its place
    let unknown = part(&clip(PLAIN), &slot(3)).bodies.remove(0).filament;
    assert_eq!(unknown, BodyFilament::One(filament(3, None, None)));
}

#[test]
fn a_color_without_a_slot_is_refused_with_its_name() {
    for model in [
        painted(r#"<object id="1" name="clip" pid="5" pindex="0">"#, &[]),
        painted(PLAIN, &[r#"pid="5" p1="0""#]),
        // also when other faces have none
        painted(PLAIN, &[r#"pid="5" p1="0""#, ""]),
    ] {
        let line = lost_of_clip(&model, "");
        let start = r##"body "clip": its color "Matte" #FF0000 has no filament slot"##;
        assert!(line.starts_with(start), "{line}");
        assert!(line.contains("filament(slot: 2"), "{line}");
    }
}

#[test]
fn faces_that_a_slot_cannot_hold_are_refused() {
    let line = lost_of_clip(&painted(PLAIN, &[r#"pid="5" p1="0""#, ""]), &slot(1));
    assert_eq!(line, r#"body "clip": only some of its faces have a color"#);
    let fading = painted(PLAIN, &[r#"pid="5" p1="0" p2="0" p3="2""#]);
    let line = lost_of_clip(&fading, &slot(1));
    assert_eq!(line, r#"body "clip": colors that change within a triangle"#);
    let both = painted(PLAIN, &[r#"pid="5" p1="0""#, r#"pid="5" p1="2""#]);
    let line = lost_of_clip(&both, &slot(1));
    let told =
        r##"body "clip": it shows "Matte" #FF0000 and #00FF00, and both have filament slot 1"##;
    assert!(line.starts_with(told), "{line}");
    let unchosen = painted(PLAIN, &[r#"paint_color="8""#, ""]);
    let line = lost_of_clip(&unchosen, "");
    assert!(line.contains("no filament slot for the rest"), "{line}");
}

#[test]
fn painted_faces_keep_their_slots_also_when_two_have_one_color() {
    let model = painted(
        PLAIN,
        &[
            r#"pid="5" p1="0""#,
            r#"pid="5" p1="1" paint_color="8""#,
            r#"paint_color="0C""#,
            r#"pid="5" p1="0""#,
        ],
    );
    let BodyFilament::Faces { filaments, of } = part(&model, &slot(1)).bodies.remove(0).filament
    else {
        panic!("the body has painted faces")
    };
    assert_eq!(
        filaments,
        [
            filament(1, Some("Matte"), Some(RED)),
            filament(2, Some("Silk"), Some(RED)),
            filament(3, None, None),
        ]
    );
    assert_eq!(of, [0, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn whatever_the_table_does_not_know_is_refused_by_name() {
    let clip = clip(PLAIN);
    let on_triangle = |text: &str| clip.replacen("<triangle ", &format!("<triangle {text} "), 1);
    for (text, told) in [
        (r#"paint_fuzzy_skin="4""#, "paint_fuzzy_skin of <triangle>"),
        (r#"paint_supports="4""#, "paint_supports of <triangle>"),
        (r#"paint_later="4""#, "paint_later of <triangle>"),
        (
            r#"xmlns:s="http://example.com/s" s:custom_supports="4""#,
            "s:custom_supports of <triangle>",
        ),
        // a stroke that divides the triangle
        (r#"paint_color="1C8""#, r#"paint_color="1C8" of <triangle>"#),
    ] {
        assert_eq!(lost_of_clip(&on_triangle(text), ""), told);
    }
    let prusa = "slic3rpe:mmu_segmentation";
    let model = on_triangle(&format!(r#"{prusa}="4""#));
    let model = model.replacen(
        "<model ",
        "<model xmlns:slic3rpe=\"http://example.com\" ",
        1,
    );
    let told = lost_of_clip(&model, "");
    assert_eq!(told, format!("{prusa} of <triangle>"));

    for (from, to, told) in [
        ("<mesh>", "<mesh><beamlattice/>", "<beamlattice>"),
        (
            "<item ",
            r#"<item printable="0" "#,
            r#"printable="0" of <item>"#,
        ),
        ("<item ", r#"<item copies="2" "#, "copies of <item>"),
        ("<object ", r#"<object slices="9" "#, "slices of <object>"),
        (
            "<object ",
            r#"<object type="support" "#,
            r#""clip" is a support or the like and no model"#,
        ),
    ] {
        assert_eq!(lost_of_clip(&clip.replacen(from, to, 1), ""), told);
    }
    for (text, told) in [
        ("<slicestack/>", "<slicestack>"),
        (
            "<metadata name=\"Nozzle\">0.6</metadata>",
            r#"the metadata "Nozzle""#,
        ),
        (
            "<metadata name=\"orca_published_config\">layer_height = 0.3</metadata>",
            r#"the metadata "orca_published_config": "layer_height = 0.3""#,
        ),
    ] {
        let model = clip.replacen("<resources>", &format!("{text}<resources>"), 1);
        let found = lost(&[(MAIN, &model)]);
        assert_eq!(found, (None, vec![told.to_owned()]));
    }
}

#[test]
fn settings_that_reach_no_part_are_refused() {
    let clip = clip(PLAIN);
    let entry = |key: &str| format!(r#"<metadata key="{key}" value="1"/>"#);
    for (config, told) in [
        (entry("layer_height"), r#"layer_height = "1""#),
        (
            format!(r#"<part id="1">{}</part>"#, entry("wall_loops")),
            r#"wall_loops = "1" of part 1"#,
        ),
        (
            format!(r#"<part id="7">{}</part>"#, entry("extruder")),
            "the filament slot of part 7, which is no mesh of the object",
        ),
        (
            entry("wall_loops") + r#"<metadata key="wall_loops" value="2"/>"#,
            r#"wall_loops = "1""#,
        ),
        ("<layer_range/>".into(), "<layer_range>"),
    ] {
        let config = format!(r#"<object id="1">{config}</object>"#);
        assert_eq!(lost_of_clip(&clip, &config), told);
    }

    // the group in the middle has settings that no slicer and no plate would find
    let brick = brick(1.0, 1.0, 1.0);
    let group = |id: usize, of: usize| {
        let of = format!(r#"<component objectid="{of}"/>"#);
        format!(r#"<object id="{id}" name="g{id}"><components>{of}</components></object>"#)
    };
    let objects = format!(
        r#"<object id="1">{brick}</object>{}{}"#,
        group(2, 1),
        group(3, 2)
    );
    let nested = model(&objects, r#"<item objectid="3"/>"#);
    let config = format!(
        r#"<config><object id="2">{}</object></config>"#,
        entry("wall_loops")
    );
    let found = lost(&[(MAIN, &nested), (CONFIG, &config)]);
    let told = "the settings of object 2, which the file does not place by itself";
    assert_eq!(found, (None, vec![told.to_owned()]));
}

#[test]
fn only_the_chosen_part_has_to_come_along() {
    let brick = brick(1.0, 1.0, 1.0);
    let objects =
        format!(r#"<object id="1" name="clip">{brick}</object><object id="2">{brick}</object>"#);
    let build = r#"<item objectid="1" printable="0"/><item objectid="2" printable="1"/>"#;
    let model = model(&objects, build);
    let files = [(MAIN, &*model)];
    // a part without a name has the one of the file and its number
    let made = parts_of(&files, Some("file-2")).unwrap();
    assert_eq!(made[0].name, "file-2");
    assert!(matches!(
        parts_of(&files, Some("clip")),
        Err(PartsError::Lost { object: Some(name), .. }) if name == "clip"
    ));
    let Err(PartsError::Unknown { available }) = parts_of(&files, Some("lid")) else {
        panic!("there is no lid")
    };
    assert_eq!(available, ["clip", "file-2"]);
}

#[test]
fn long_texts_that_say_nothing_about_the_print_are_fine() {
    let long = "A clip &amp; more. ".repeat(20_000);
    let about = format!(
        "<metadata name=\"Description\">{long}<b>bold</b></metadata><metadata name=\"Nozzle\">{long}<b>1</b></metadata>"
    );
    let model = clip(PLAIN).replacen("<resources>", &format!("{about}<resources>"), 1);
    // who reads only shapes never looks at them
    assert_eq!(read(&model).unwrap().parts.len(), 1);
    let found = lost(&[(MAIN, &model)]);
    assert_eq!(found, (None, vec![r#"the metadata "Nozzle""#.to_owned()]));
    let model = model.replace("Nozzle", "Title");
    assert_eq!(parts_of(&[(MAIN, &model)], None).unwrap().len(), 1);
}

#[test]
fn folders_in_an_archive_are_fine_and_unknown_files_are_not() {
    let clip = clip(PLAIN);
    let found = lost(&[(MAIN, &clip), ("Metadata/custom_gcode.xml", "")]);
    let told = r#"the file "Metadata/custom_gcode.xml""#.to_owned();
    assert_eq!(found, (None, vec![told]));

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for folder in ["3D/", "Metadata/", "_rels/"] {
        zip.add_directory(folder, SimpleFileOptions::default())
            .unwrap();
    }
    for (name, text) in [
        ("_rels/.rels", RELS),
        (MAIN, &clip),
        ("Metadata/plate_1.png", "picture"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let data = zip.finish().unwrap().into_inner();
    assert_eq!(read_threemf_parts(&data, "file", None).unwrap().len(), 1);
}

#[test]
fn a_part_in_inches_keeps_its_size() {
    let brick = brick(1.0, 2.0, 0.5);
    let object = format!("{PLAIN}{brick}</object>");
    let made = parts_of(&[(MAIN, &model_in(&object, ONE, "inch", ""))], None).unwrap();
    let points = made[0].bodies[0].mesh.mesh().points();
    let highest = |of: fn(&feruscad_kernel::V3) -> f64| points.iter().map(of).fold(0.0, f64::max);
    let lowest = |of: fn(&feruscad_kernel::V3) -> f64| points.iter().map(of).fold(0.0, f64::min);
    assert_near(highest(|p| p.x) - lowest(|p| p.x), 25.4, 1e-9);
    assert_near(highest(|p| p.y) - lowest(|p| p.y), 50.8, 1e-9);
    assert_near(highest(|p| p.z) - lowest(|p| p.z), 12.7, 1e-9);
}

#[test]
fn a_small_file_cannot_ask_for_much_memory_or_time() {
    let many = |count: usize, of: usize| format!(r#"<component objectid="{of}"/>"#).repeat(count);
    let objects = format!(
        concat!(
            r#"<object id="1" name="{}"><mesh><vertices><vertex x="0" y="0" z="0"/></vertices><triangles/></mesh></object>"#,
            r#"<object id="2"><components>{}</components></object>"#,
            r#"<object id="3"><components>{}</components></object>"#
        ),
        "n".repeat(1000),
        many(101, 1),
        many(100, 2),
    );
    let crowd = model(&objects, r#"<item objectid="3"/>"#);
    let Err(PartsError::File(error)) = parts_of(&[(MAIN, &crowd)], None) else {
        panic!("it has too many meshes")
    };
    assert_eq!(error.kind, Kind::TooMany { most: 10_000 });

    let clip = clip(PLAIN);
    let long = format!(
        r#"<metadata key="wall_loops" value="{}"/>"#,
        "1".repeat(5000)
    );
    let told = lost_of_clip(&clip, &format!(r#"<object id="1">{long}</object>"#));
    assert!(told.len() < 200, "{told}");
    let long = format!("<object {}=\"1\" ", "k".repeat(5000));
    let told = lost_of_clip(&clip.replacen("<object ", &long, 1), "");
    assert!(told.starts_with("kkk") && told.len() < 700, "{told}");
    let long = painted(PLAIN, &[r#"pid="5" p1="0""#]).replacen("Matte", &"m".repeat(900), 1);
    let told = lost_of_clip(&long, &slot(1));
    assert!(
        told.contains("the filament of slot 1 is called") && told.len() < 400,
        "{told}"
    );

    let colors = r##"<base name="m" displaycolor="#102030"/>"##.repeat(10_000);
    let list = format!(r#"<basematerials id="5">{colors}</basematerials><object "#);
    let model = clip.replacen("<object ", &list, 1);
    let mut inside = None;
    let budget = Budget {
        time: Some(Duration::ZERO),
        ..Budget::default()
    };
    let limit = budget.run(|| inside = Some(parts_of(&[(MAIN, &model)], None)));
    assert!(limit.is_err());
    assert!(
        matches!(inside, Some(Err(PartsError::File(_)))),
        "{inside:?}"
    );
}

#[test]
fn a_build_without_items_is_refused_when_it_leaves_out_a_group() {
    let brick = brick(1.0, 1.0, 1.0);
    let mesh = format!(r#"<object id="1" name="clip">{brick}</object>"#);
    let group =
        r#"<object id="2" name="pair"><components><component objectid="1"/></components></object>"#;
    let grouped = model(&format!("{mesh}{group}"), "");
    let (object, lines) = lost(&[(MAIN, &grouped)]);
    assert_eq!((object, lines.len()), (None, 1));
    assert!(lines[0].starts_with("its build has no items"), "{lines:?}");
    // the other readers give the meshes as before
    assert_eq!(read(&grouped).unwrap().parts.len(), 1);
    assert_eq!(part(&model(&mesh, ""), "").name, "clip");
}

#[test]
fn a_slot_that_no_slicer_looks_at_is_told_and_not_taken() {
    let config = |whole: &str, own: u8| {
        format!(
            r#"<object id="1">{whole}<part id="1"><metadata key="extruder" value="{own}"/></part></object>"#
        )
    };
    let first = r#"<metadata key="extruder" value="1"/>"#;
    let body = |config: &str| part(&clip(PLAIN), config).bodies.remove(0);
    let other = body(&config(first, 2));
    assert_eq!(other.filament, BodyFilament::One(filament(1, None, None)));
    assert_eq!(other.idle_slot.map(|n| n.get()), Some(2));
    let same = body(&config(first, 1));
    assert_eq!(same.filament, BodyFilament::One(filament(1, None, None)));
    assert_eq!(same.idle_slot, None);
    let only = body(&config("", 2));
    assert_eq!(only.filament, BodyFilament::Unnamed);
    assert_eq!(only.idle_slot.map(|n| n.get()), Some(2));

    let red = painted(PLAIN, &[r#"pid="5" p1="0""#]);
    let told = lost_of_clip(&red, &config("", 2));
    let why =
        "has no filament slot, as slot 2 of the only mesh does not count and the object has none";
    assert!(told.contains(why), "{told}");
}

#[test]
fn a_color_on_a_group_is_refused() {
    let brick = brick(1.0, 1.0, 1.0);
    let objects = format!(
        concat!(
            r##"<basematerials id="5"><base name="Matte" displaycolor="#FF0000"/></basematerials>"##,
            r#"<object id="2">{}</object><object id="1" name="clip" pid="5" pindex="0">"#,
            r#"<components><component objectid="2"/></components></object>"#
        ),
        brick
    );
    let told = lost_of_clip(&model(&objects, ONE), &slot(1));
    assert!(
        told.starts_with("the color of an object made of components"),
        "{told}"
    );
}
