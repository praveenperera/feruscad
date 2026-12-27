//! Printable assemblies and faults that must stop an export

#[path = "shared/folder.rs"]
mod folder;

use std::fs;

use feruscad::{Solid, StepFile, mm};
use folder::{Folder, assert_has};
use serde_json::{Value, json};

const BIN: &str = include_str!("../../../models/benchmarks/screw-lid-bin.fcad");
const BRACKET: &str = include_str!("../../../models/benchmarks/gusseted-motor-bracket.fcad");
const FILTER: &str = include_str!("../../../models/benchmarks/filter-wheel.fcad");
const DRIVE: &str = include_str!("../../../models/benchmarks/geared-drive-housing.fcad");

fn run(folder: &Folder, args: &[&str], expected: i32) -> Value {
    let (exit, text) = folder.told(args);
    assert_eq!(exit, expected, "{args:?}\n{text}");
    let result: Value = serde_json::from_str(&text).expect("one CLI report");
    assert_eq!(result["ok"], expected == 0, "{args:?}\n{text}");
    result
}

fn round_trip(name: &str, model: &str, cases: usize, printed: &[&str], references: &[&str]) {
    let folder = Folder::new(name, &[("model.fcad", model)]);
    let check = run(&folder, &["check", "model.fcad", "--json"], 0);
    for count in ["warnings", "excepted", "skipped", "open"] {
        assert_eq!(check["report"]["counts"][count], 0, "{check}");
    }
    let tests = run(&folder, &["test", "model.fcad", "--json"], 0);
    assert_eq!(
        tests["counts"],
        json!({"pass": cases, "fail": 0, "not_clear": 0}),
        "{tests}"
    );

    let export = run(
        &folder,
        &[
            "export",
            "model.fcad",
            "--out",
            "out",
            "--step",
            "out.step",
            "--json",
        ],
        0,
    );
    let step = &export["export"]["step"];
    let assembly = [printed, references].concat();
    assert_eq!(step["bodies"], assembly.len(), "{step}");
    assert_eq!(step["faceted_curves"], 0, "{step}");
    assert!(step["exact_curves"].as_u64().unwrap() > 0, "{step}");
    let text = fs::read_to_string(folder.0.join("out.step")).unwrap();
    assert_has(
        &text,
        &["ISO-10303-21;", "CYLINDRICAL_SURFACE(", "END-ISO-10303-21;"],
    );
    check_cuts(name, &StepFile::read(text.as_bytes()).unwrap());

    // read the actual solids back, including bought parts only in the assembly
    for (file, names) in [("out/model.3mf", printed), ("out.step", &assembly[..])] {
        let measured = run(&folder, &["measure", file, "--json"], 0);
        let parts = measured["parts"].as_array().unwrap();
        assert_eq!(parts.len(), names.len(), "{measured}");
        for &name in names {
            assert!(
                parts
                    .iter()
                    .any(|p| p["name"] == name && p["volume_mm3"].as_f64().unwrap() > 0.0),
                "{file} lacks {name}: {measured}"
            );
        }
    }
}

// these cuts exercise the Rust reader and kernel, independently of Open Cascade
fn check_cuts(assembly: &str, step: &StepFile) {
    for body in step.bodies() {
        let solid = body.solid().unwrap();
        let name = body.name();
        let c = solid.centroid();
        // the centroid misses the middle by volume on L sections, headed bolts and hollow shells
        let (x, z) = match (assembly, name) {
            (_, "bin") => (mm(0.137), mm(22.3)),
            (_, "lid") => (mm(0.137), mm(54.0)),
            (_, "mount") => (mm(10.0), mm(9.0)),
            (_, "housing") => (c.x, mm(3.6)),
            (_, "shuttle") => (mm(46.0), mm(13.3)),
            ("bracket", bolt) if bolt.starts_with("bolt-") => (mm(5.5), c.z),
            (_, bolt) if bolt.starts_with("foot-bolt-") => (c.x, mm(3.1)),
            (_, bolt) if bolt.starts_with("cover-bolt-") => (c.x, mm(14.9)),
            (_, "end-bolt") => (c.x, mm(11.4)),
            ("drive", bolt) if bolt.starts_with("bolt-") => (c.x, mm(0.4)),
            _ => (c.x, c.z),
        };
        let reach = mm(100.0);
        let side = reach * 2.0;
        for center in [(x + reach, c.y, c.z), (c.x, c.y, z + reach)] {
            let tool = Solid::block(side, side, side, center).unwrap();
            let cut = solid.cut(&tool).unwrap();
            let fraction = cut.volume().in_mm3() / solid.volume().in_mm3();
            assert!(
                (0.44..=0.56).contains(&fraction),
                "{name} at {center:?} left {fraction}"
            );
        }
    }
}

#[test]
fn screw_lid_bin() {
    round_trip("bin", BIN, 3, &["bin", "lid"], &[]);
}

#[test]
fn gusseted_motor_bracket() {
    round_trip(
        "bracket",
        BRACKET,
        3,
        &["mount"],
        &[
            "motor",
            "bolt-0",
            "bolt-1",
            "bolt-2",
            "bolt-3",
            "foot-bolt-0",
            "foot-bolt-1",
            "foot-bolt-2",
            "foot-bolt-3",
        ],
    );
}

#[test]
fn filter_wheel() {
    round_trip(
        "filters",
        FILTER,
        2,
        &["base", "wheel", "collar"],
        &[
            "shaft",
            "end-bolt",
            "index-pin",
            "light",
            "filter-0",
            "filter-1",
            "filter-2",
            "filter-3",
        ],
    );
}

#[test]
fn geared_drive_housing() {
    round_trip(
        "drive",
        DRIVE,
        2,
        &["housing", "cover", "pinion", "output", "shuttle"],
        &[
            "motor",
            "bolt-0",
            "bolt-1",
            "cover-bolt-0",
            "cover-bolt-1",
            "cover-bolt-2",
            "cover-bolt-3",
        ],
    );
}

fn broken_check(model: &str, from: &str, to: &str) -> Value {
    assert_eq!(model.matches(from).count(), 1, "expected one {from:?}");
    let broken = model.replace(from, to);
    let folder = Folder::new(
        &format!("fault-{:?}", std::thread::current().id()),
        &[("fault.fcad", &broken)],
    );
    run(&folder, &["check", "fault.fcad", "--json"], 1)
}

fn refused(model: &str, from: &str, to: &str, reason: &str) {
    let result = broken_check(model, from, to);
    let problems = result["problems"].as_array().unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p["code"] == "refused" && p["message"] == reason),
        "{result}"
    );
}

fn fault(model: &str, from: &str, to: &str, check: &str) {
    let result = broken_check(model, from, to);
    // a parse error or inconclusive check cannot stand in for a detected fault
    let answers = result["report"]["answers"].as_array().unwrap();
    assert!(
        answers
            .iter()
            .any(|a| a["id"] == check && a["verdict"] == "fails"),
        "expected {check}: {result}"
    );
}

#[test]
fn either_missing_thread_releases_the_lid() {
    for ridge in [".join(lead(neck, false)?)?", ".join(inside)?"] {
        fault(BIN, ridge, "", "play:lid/+z/at-most");
    }
}

#[test]
fn wrong_lead_binds_while_opening() {
    fault(BIN, "per_turn: pitch", "per_turn: 3mm", "motion:bin+lid");
}

#[test]
fn mistimed_lid_hits_thread() {
    fault(
        BIN,
        "turn(180deg, around: Z)",
        "turn(90deg, around: Z)",
        "overlap:bin+lid",
    );
}

#[test]
fn pilot_hits_undersized_bore() {
    fault(
        BRACKET,
        "radius: 11.3mm",
        "radius: 10.5mm",
        "overlap:mount+motor",
    );
}

#[test]
fn motor_screws_miss_their_holes() {
    fault(
        BRACKET,
        "side * 15.5mm",
        "side * 13mm",
        "overlap:mount+bolt-0",
    );
    fault(
        DRIVE,
        "at: (0mm, y, -1mm)",
        "at: (3mm, y, -1mm)",
        "overlap:housing+bolt-0",
    );
}

#[test]
fn bracket_needs_both_gussets_and_full_stock() {
    refused(
        BRACKET,
        ".join_all(braces)?",
        "",
        "both sides need a full 5 mm gusset",
    );
    refused(
        BRACKET,
        "stock = 6mm",
        "stock = 3mm",
        "the base and upright need 6 mm stock",
    );
}

#[test]
fn index_pin_needs_a_notch() {
    fault(FILTER, ".cut(notch)?", "", "overlap:wheel+index-pin");
    fault(
        FILTER,
        "disc.cut(beam)?.cut(seat)?.cut(notch)?",
        "let cut = disc.cut(beam)?.cut(seat)?\n        if i == 2 { cut } else { cut.cut(notch)? }",
        "clearance:wheel+index-pin/-70,0,0",
    );
}

#[test]
fn filter_seat_and_light_path_must_align() {
    fault(
        FILTER,
        "(track, 0mm, -1mm)",
        "(track - 6mm, 8mm, -1mm)",
        "overlap:base+light",
    );
    fault(
        FILTER,
        "radius: 10.2mm",
        "radius: 9.5mm",
        "overlap:wheel+filter-0",
    );
}

#[test]
fn round_shaft_loses_drive() {
    fault(
        FILTER,
        "flat = 2.8mm",
        "flat = 4.1mm",
        "play:wheel+filter-0+filter-1+filter-2+filter-3/ccw/+z/0,0,0/without:index-pin+light/at-most",
    );
}

#[test]
fn collar_loses_end_play() {
    fault(
        FILTER,
        "end_play = 0.35mm",
        "end_play = 0mm",
        "clearance:wheel+collar",
    );
}

#[test]
fn filter_pocket_leaves_thin_rim() {
    fault(FILTER, "track = 19.5mm", "track = 21mm", "body-width:wheel");
}

#[test]
fn short_pin_barely_reaches_the_slot() {
    refused(
        DRIVE,
        "height: 5mm, at: (center + throw",
        "height: 1.6mm, at: (center + throw",
        "the drive pin must enter the slot by at least 3 mm",
    );
}

#[test]
fn wide_slot_loses_drive() {
    fault(
        DRIVE,
        "width: 5.6mm",
        "width: 6.6mm",
        "play:shuttle/-x/at-most",
    );
}

#[test]
fn short_slot_jams_the_drive_pin() {
    for short in ["depth: 5.6mm", "depth: throw + 5.6mm"] {
        fault(
            DRIVE,
            "depth: 2 * throw + 5.6mm",
            short,
            "motion:output+shuttle",
        );
    }
}

#[test]
fn cover_screws_need_aligned_holes() {
    fault(
        DRIVE,
        "lid.cut_all(holes)?",
        "lid",
        "overlap:cover+cover-bolt-0",
    );
    fault(
        DRIVE,
        "let holes = for y in [-23mm, 23mm]",
        "let holes = for y in [-18mm, 18mm]",
        "overlap:cover+cover-bolt-0",
    );
}

#[test]
fn cover_screws_need_bosses_with_deep_pilots() {
    let thread = "fastener:cover+housing/-16,-23,18.5/-z/thread";
    let boss = "shell.join(boss)?.cut(tap)?";
    fault(DRIVE, boss, "shell.join(boss)?", thread);
    fault(DRIVE, boss, "shell", thread);
    fault(
        DRIVE,
        "height: 11mm, at: (x, y, roof - 10mm)",
        "height: 4mm, at: (x, y, roof - 3mm)",
        thread,
    );
}

#[test]
fn collar_screw_needs_its_hole_and_thread() {
    fault(
        FILTER,
        ".with_holes([circle(radius: 1.8mm)?])?",
        "",
        "overlap:collar+end-bolt",
    );
    fault(FILTER, ".cut(tap)?", "", "overlap:shaft+end-bolt");
}

#[test]
fn foot_bolts_need_clear_holes() {
    fault(BRACKET, ".cut_all(feet)?", "", "overlap:mount+foot-bolt-0");
    fault(
        BRACKET,
        "side * base_row, -1mm",
        "side * 13mm, -1mm",
        "overlap:mount+foot-bolt-0",
    );
    fault(
        BRACKET,
        "radius: printer.hole(5.5mm) / 2",
        "radius: 2.5mm",
        "clearance:mount+foot-bolt-0/0,0,1",
    );
}

#[test]
fn shuttle_needs_both_ledges() {
    let reason = "both ends of the shuttle need a ledge for the full stroke";
    refused(DRIVE, "let shell = shell.join_all(ledges)?", "", reason);
    refused(DRIVE, "for y in [-26mm, 26mm]", "for y in [-26mm]", reason);
    refused(DRIVE, "box(width: 40mm", "box(width: 20mm", reason);
    fault(
        DRIVE,
        "rail - 0.4mm",
        "rail - 1.4mm",
        "play:shuttle/-z/without:output/at-most",
    );
}

#[test]
fn short_journal_loses_the_output_gear() {
    refused(
        DRIVE,
        "height: face - floor + 0.8mm",
        "height: 2mm",
        "the journal must carry 5 mm of the output gear",
    );
}

#[test]
fn half_tooth_error_jams_gears() {
    fault(
        DRIVE,
        "driver.solid()",
        "driver.solid().moved(turn(10deg, around: Z))?",
        "overlap:pinion+output",
    );
}

#[test]
fn missing_teeth_lose_drive() {
    let reason = "every tooth must drive both ways across its face";
    let output = "driven.solid().moved(mesh.place)?";
    let pinion = "driver.solid()";
    let faults = [
        // a third of the output teeth
        (
            output,
            "box(width: 40mm, depth: 20mm, height: 10mm, center: (center, 23mm, 5mm))?",
        ),
        // one tooth of either gear, where its neighbors carry the load for most of the way
        (
            output,
            "cylinder(radius: 1.9mm, height: 8mm, at: (center + 22.9mm * cos(54deg), 22.9mm * sin(54deg), -1mm))?",
        ),
        (
            pinion,
            "cylinder(radius: 1.9mm, height: 8mm, at: (-13.9mm, 0mm, -1mm))?",
        ),
        // half the width of every output tooth
        (
            output,
            "cylinder(radius: 30mm, height: 5mm, at: (center, 0mm, 3mm))?.cut(cylinder(radius: 20.7mm, height: 7mm, at: (center, 0mm, 2mm))?)?",
        ),
    ];
    for (gear, cut) in faults {
        refused(DRIVE, gear, &format!("{gear}.cut({cut})?"), reason);
    }
}

#[test]
fn pinion_needs_the_flat_of_the_motor_shaft() {
    let spins = "play:pinion/ccw/+z/0,0,0/without:output/at-most";
    let round_bore = "cylinder(radius: 2.6mm, height: 8mm, at: (0mm, 0mm, lift - 1mm))?";
    fault(DRIVE, ".cut(bore)?", &format!(".cut({round_bore})?"), spins);
    // without the flat on either of them
    fault(
        DRIVE,
        "center: (4mm + gap, 0mm,",
        "center: (8mm + gap, 0mm,",
        spins,
    );
    // a round shaft does not go into the bore
    fault(
        DRIVE,
        "motor_shaft(gap: 0mm, from: -1mm, to: 10mm)?",
        "cylinder(radius: 2.5mm, height: 11mm, at: (0mm, 0mm, -1mm))?",
        "overlap:pinion+motor",
    );
}

#[test]
fn pinion_climbs_without_its_stop() {
    fault(DRIVE, ".join(stop)?", "", "play:pinion/+z/at-most");
}

#[test]
fn motor_screws_need_threads_and_room_at_the_tip() {
    let bracket = "fastener:mount+motor/6,15.5,18.5/-x";
    let drive = "fastener:housing+motor/0,-12,2/-z";
    for (model, screw, length, check) in [
        // the tip ends flush with the face of the motor
        (
            BRACKET,
            ".M3, 10mm",
            ".M3, 6mm",
            format!("{bracket}/thread"),
        ),
        (
            BRACKET,
            ".M3, 10mm",
            ".M3, 8mm",
            format!("{bracket}/thread"),
        ),
        (BRACKET, ".M3, 10mm", ".M3, 12mm", format!("{bracket}/tip")),
        (DRIVE, ".M3, 6mm", ".M3, 4mm", format!("{drive}/thread")),
        (DRIVE, ".M3, 6mm", ".M3, 8mm", format!("{drive}/tip")),
    ] {
        fault(model, screw, length, &check);
    }
}
