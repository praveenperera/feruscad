//! Trials of fits, from a coupon to what its log supports

#[path = "shared/folder.rs"]
mod folder;

use std::fs;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

const PRINTER: &str = r#"{"format": "kit-printer", "version": 1, "name": "printer-a",
  "bed_mm": { "width": 220, "depth": 220, "height": 200 }}"#;

const SETUP: [&str; 14] = [
    "--filament",
    "PLA Pro",
    "--slicer",
    "slicer 2.3, 0.20 mm",
    "--nozzle",
    "0.4",
    "--layer",
    "0.2",
    "--walls",
    "3",
    "--flow",
    "98",
    "--temp",
    "210",
];

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).expect("one JSON object")
}

fn with_printer(name: &str) -> Folder {
    Folder::new(name, &[("printer.json", PRINTER)])
}

/// Openings of one size, tried with a gap on each side
fn recorded(folder: &Folder, id: &str, size: &str, kind: &str, trials: &[(&str, &str)]) {
    let texts: Vec<_> = trials
        .iter()
        .enumerate()
        .map(|(i, (gap, fit))| (format!("own-{i}={gap}"), format!("own-{i}={fit}")))
        .collect();
    let mut all = vec![
        "fit",
        "record",
        "--kind",
        kind,
        "--size",
        size,
        "--per-side",
    ];
    for (feature, trial) in &texts {
        all.extend(["--feature", feature, "--trial", trial]);
    }
    all.extend(["--id", id, "--date", "2026-12-20", "--outcome", "worked"]);
    all.extend(["--model", "latch", "--revision", "a1"]);
    let (exit, text) = folder.told(&[&all[..], &SETUP].concat());
    assert_eq!(exit, 0, "{text}");
}

#[cfg(unix)]
#[test]
fn recording_creates_a_missing_log_behind_a_link() {
    use std::os::unix::fs::symlink;

    let folder = with_printer("fit-log-new-link");
    let link = folder.0.join("fit-log.jsonl");
    let logs = folder.0.join("logs");
    fs::create_dir(&logs).unwrap();
    symlink("logs/current", &link).unwrap();
    symlink("trials.jsonl", logs.join("current")).unwrap();
    recorded(&folder, "p-1", "4", "pin-in-hole", &[("0", "snug")]);
    assert!(link.is_symlink());
    assert!(logs.join("current").is_symlink());
    let log = fs::read_to_string(logs.join("trials.jsonl")).unwrap();
    assert_eq!(parsed(&log)["id"], "p-1");
}

#[cfg(unix)]
#[test]
fn recording_preserves_the_log_link_and_target_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let folder = with_printer("fit-log-link");
    let target = folder.0.join("trials.jsonl");
    let link = folder.0.join("fit-log.jsonl");
    fs::write(&target, "").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("trials.jsonl", &link).unwrap();
    recorded(&folder, "p-1", "4", "pin-in-hole", &[("0", "snug")]);
    assert!(link.is_symlink());
    let metadata = fs::metadata(target).unwrap();
    assert!(metadata.len() > 0);
    assert_eq!(metadata.permissions().mode() & 0o777, 0o640);
}

fn asked(folder: &Folder, kind: &str, size: &str, more: &[&str]) -> (i32, String) {
    let query = ["fit", "query", "--kind", kind, "--size", size];
    folder.told(&[&query[..], &SETUP, more].concat())
}

/// The gap for a snug fit changes with the size: 0 for a pin of 4 mm, and 0.05 for one of 10 mm
fn with_two_sizes(name: &str) -> Folder {
    let folder = with_printer(name);
    let small = [("-0.05", "wont-fit"), ("0", "snug"), ("0.05", "sliding")];
    recorded(&folder, "p-1", "4", "pin-in-hole", &small);
    let large = [("0", "press-required"), ("0.05", "snug"), ("0.1", "loose")];
    recorded(&folder, "p-2", "10", "pin-in-hole", &large);
    folder
}

#[test]
fn a_coupon_has_its_files_and_the_command_that_records_it() {
    let folder = with_printer("fit-coupon");
    let coupon = [
        "fit",
        "coupon",
        "--kind",
        "tab-in-slot",
        "--size",
        "4",
        "--size",
        "10",
        "--steps",
        "-0.03,0,0.03",
    ];
    let (exit, text) = folder.told(&[&coupon[..], &["--per-side"]].concat());
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "4@-03",
            "interference (−)",
            "10@0",
            "line-to-line (0)",
            "clearance (+)",
            "wrote out/fit-coupon/fit-coupon.3mf\n",
            "wrote out/fit-coupon/coupon.json\n",
            "underlined S",
            "feruscad fit record --manifest out/fit-coupon/coupon.json",
            "--profile printer.json",
            "--trial 10@03=FIT",
        ],
    );
    let out = folder.0.join("out/fit-coupon");
    let mesh = fs::read(out.join("fit-coupon.3mf")).unwrap();
    assert!(mesh.starts_with(b"PK"));
    let sheet = parsed(&fs::read_to_string(out.join("coupon.json")).unwrap());
    let first = &sheet["targets"][0];
    assert_eq!(first["target_mm"], 3.94);
    assert_eq!(
        first["designed_gap"],
        json!({"per_side_mm": -0.03, "total_mm": -0.06, "basis": "per_side", "designed": "interference"})
    );

    let total = ["--total", "--json", "--out", "both"];
    let (exit, text) = folder.told(&[&coupon[..], &total].concat());
    assert_eq!(exit, 0, "{text}");
    let told = parsed(&text);
    assert_eq!(told["ok"], true);
    assert_eq!(told["manifest_file"], "both/coupon.json");
    assert_eq!(told["manifest"]["targets"][0]["target_mm"], 3.97);
    assert_eq!(told["profile_digest"].as_str().unwrap().len(), 64);
}

#[test]
fn a_coupon_does_not_guess_what_its_steps_count() {
    let folder = with_printer("fit-basis");
    let coupon = ["fit", "coupon", "--kind", "pin-in-hole", "--size", "4"];
    let steps = [&coupon[..], &["--steps", "0,0.03"]].concat();
    for wrong in [
        steps.clone(),
        [&steps[..], &["--per-side", "--total"]].concat(),
        [&coupon[..], &["--per-side"]].concat(),
        [&coupon[..], &["--per-side", "--steps", "0,0.015"]].concat(),
        [&coupon[..], &["--per-side", "--steps", "0,0"]].concat(),
    ] {
        let output = folder.run(&wrong);
        assert!(!output.status.success(), "{wrong:?}");
        assert!(!folder.0.join("out").exists(), "{wrong:?}");
    }
    let output = folder.run(&steps);
    let told = [output.stdout, output.stderr].concat();
    assert_has(
        &String::from_utf8(told).unwrap(),
        &["--per-side", "--total"],
    );
}

#[test]
fn a_print_of_a_coupon_goes_into_the_log_once() {
    let folder = with_printer("fit-record");
    let coupon = [
        "fit",
        "coupon",
        "--kind",
        "pin-in-hole",
        "--size",
        "4",
        "--steps=-0.03,0,0.03",
        "--per-side",
    ];
    assert_eq!(folder.told(&coupon).0, 0);
    let record = |id: &str, trials: &[&str]| {
        let mut all = vec!["fit", "record", "--manifest", "out/fit-coupon/coupon.json"];
        all.extend(["--id", id, "--date", "2026-12-20", "--outcome", "worked"]);
        for own in trials {
            all.extend(["--trial", own]);
        }
        folder.told(&[&all[..], &SETUP].concat())
    };
    let (exit, text) = record("p-1", &["4@-03=press-required", "4@0=snug:3.97"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &["recorded p-1 in fit-log.jsonl, which has 1 print now\n"],
    );

    let log = folder.0.join("fit-log.jsonl");
    let before = fs::read_to_string(&log).unwrap();
    assert_eq!(before.lines().count(), 1);
    let run = parsed(&before);
    assert_eq!(run["model"], "fit-coupon");
    assert_eq!(run["setup"]["printer"], "printer-a");
    assert_eq!(
        run["trials"][1],
        json!({"feature": "4@0", "kind": {"PinInHole": "Upright"}, "nominal_mm": 4.0,
            "designed_gap": {"value_mm": 0.0, "basis": "per_side"},
            "observed_fit": "Snug", "engagement_mm": 5.0, "actual_mm": 3.97})
    );

    for (id, trials, why) in [
        ("p-1", &["4@0=snug"][..], "p-1"),
        ("p-2", &["4@0=snug", "4@0=loose"], "4@0"),
        ("p-2", &["4@07=snug"], "there are 4@-03, 4@0, 4@03"),
        ("p-2", &["pin-1=snug"], "it is a mate"),
        ("p-2", &[], "give a --trial"),
    ] {
        let (exit, text) = record(id, trials);
        assert_ne!(exit, 0, "{trials:?}: {text}");
        assert_has(&text, &[why]);
        assert_eq!(fs::read_to_string(&log).unwrap(), before, "{trials:?}");
    }
    assert!(
        !folder
            .run(&["fit", "record", "--trial", "4@0=fine"])
            .status
            .success()
    );

    let lock = folder.0.join("fit-log.jsonl.lock");
    let held = fs::OpenOptions::new().write(true).open(&lock).unwrap();
    held.try_lock().unwrap();
    held.unlock().unwrap();
    let mut old = fs::File::open(&log).unwrap();
    assert_eq!(record("p-2", &["4@0=snug"]).0, 0);
    assert_eq!(std::io::read_to_string(&mut old).unwrap(), before);
    let after = fs::read_to_string(&log).unwrap();
    assert_eq!(after.lines().map(parsed).count(), 2);
    held.try_lock().unwrap();
    assert!(fs::File::open(&lock).unwrap().try_lock().is_err());
    held.unlock().unwrap();

    let manifest = folder.0.join("out/fit-coupon/coupon.json");
    let original = fs::read_to_string(&manifest).unwrap();
    let mut duplicate = parsed(&original);
    let first = duplicate["targets"][0].clone();
    duplicate["targets"].as_array_mut().unwrap().push(first);
    fs::write(&manifest, duplicate.to_string()).unwrap();
    let (exit, text) = record("p-3", &["4@0=snug"]);
    assert_ne!(exit, 0);
    assert_has(&text, &["duplicate feature"]);
    assert_eq!(fs::read_to_string(&log).unwrap(), after);
    fs::write(manifest, original).unwrap();

    // a line that somebody broke stays as it is, and nothing goes behind it
    fs::write(&log, "{\n").unwrap();
    let (exit, text) = record("p-2", &["4@0=snug"]);
    assert_ne!(exit, 0, "{text}");
    assert_eq!(fs::read_to_string(&log).unwrap(), "{\n");
}

#[test]
fn signed_targets_and_coupon_suggestions_are_actionable() {
    let folder = with_printer("fit-signed");
    recorded(
        &folder,
        "plate",
        "4",
        "tab-in-slot",
        &[("0.02", "snug"), ("-0.01", "press-required")],
    );
    let (_, text) = asked(&folder, "tab-in-slot", "4", &["--want", "snug"]);
    assert_has(
        &text,
        &[
            "gap: 0.02mm, within: 0.01mm, along: X",
            "slot width direction",
        ],
    );
    let (_, text) = asked(&folder, "tab-in-slot", "4", &["--want", "press"]);
    assert_has(&text, &["overlap: 0.01mm, within: 0.005mm"]);
    let (_, text) = asked(
        &folder,
        "tab-in-slot",
        "4.125",
        &["--want", "snug", "--profile", "printer.json", "--json"],
    );
    let json = parsed(&text);
    let command = json["answers"][0]["next"].as_str().unwrap();
    assert_has(command, &["--size 4.13 ", "--printer printer.json"]);
    let (exit, text) = folder.told(&command.split_whitespace().skip(1).collect::<Vec<_>>());
    assert_eq!(exit, 0, "{text}");
}

#[test]
fn a_clearance_below_resolution_has_dimensions_without_a_check() {
    let folder = with_printer("fit-tiny-gap");
    let record = [
        "fit",
        "record",
        "--kind",
        "pin-in-hole",
        "--size",
        "4",
        "--total",
        "--feature",
        "hole=0.000001",
        "--trial",
        "hole=snug",
        "--id",
        "p-1",
        "--date",
        "2026-12-20",
        "--outcome",
        "worked",
        "--model",
        "plate",
        "--revision",
        "a1",
    ];
    let (exit, text) = folder.told(&[&record[..], &SETUP].concat());
    assert_eq!(exit, 0, "{text}");
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &["--want", "snug", "--json"]);
    assert_eq!(exit, 0, "{text}");
    assert_eq!(
        parsed(&text)["answers"][0]["draw"],
        json!({"mate_mm":4.0, "opening_mm":4.000001})
    );
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &["--want", "snug"]);
    assert_eq!(exit, 0, "{text}");
    assert!(
        text.contains("below the clearance check resolution"),
        "{text}"
    );
    assert!(!text.contains("In a model"), "{text}");
}

#[test]
fn a_size_that_somebody_tried_has_a_gap() {
    let folder = with_two_sizes("fit-query");
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &["--want", "snug"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "snug at 4 mm: draw 0 mm per side, 0 mm total, which is line-to-line (0)\n",
            "the opening is 4 mm wide for a mate of 4 mm. In a model: `line_to_line(a, b, around: Z)?`\n",
            "next tighter: -0.05 mm per side, -0.1 mm total: wont-fit in p-1\n",
            "next looser: +0.05 mm per side, +0.1 mm total: sliding in p-1\n",
            "one print cannot show",
        ],
    );

    let (exit, text) = asked(&folder, "pin-in-hole", "10", &["--want", "snug", "--json"]);
    assert_eq!(exit, 0, "{text}");
    let told = parsed(&text);
    let own = &told["answers"][0];
    assert_eq!(told["ok"], true);
    assert_eq!(own["status"], "supported");
    assert_eq!(own["want"], "snug");
    assert_eq!(own["answer"]["recommended"]["per_side_mm"], 0.05);
    assert_eq!(
        own["draw"],
        json!({"mate_mm": 10.0, "opening_mm": 10.1, "check": "clearance(a, b, gap: 0.05mm, around: Z)?", "direction":"Set around to the hole axis (Z here). For seated clearance, use pulled to lift the pin off the floor."})
    );
    assert_eq!(told["chosen_gap"], Value::Null);
    assert_eq!(
        asked(&folder, "pin-in-hole", "10", &["--want", "press"]).0,
        0
    );
    // a trial says this, and nobody asks for it
    let output = folder.run(&["fit", "query", "--want", "press-required"]);
    assert_eq!(output.status.code(), Some(2));

    // the other way around: what one gap gave
    let gap = ["--at-gap", "0", "--per-side"];
    let (exit, text) = asked(&folder, "pin-in-hole", "10", &gap);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &["at 10 mm: press-required, from 1 print at 10 mm\n"],
    );
}

#[test]
fn a_gap_that_the_caller_chose_stays() {
    let folder = with_two_sizes("fit-chosen");
    let chosen = |gap: &str, more: &[&str]| {
        let all = [&["--want", "snug", "--at-gap", gap, "--per-side"], more].concat();
        asked(&folder, "pin-in-hole", "10", &all)
    };
    let (exit, text) = chosen("0.05", &[]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &["stays as you chose it: the prints support it for snug\n"],
    );

    let (exit, text) = chosen("0.1", &[]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "your gap of +0.1 mm per side, +0.2 mm total stays as you chose it: the prints gave another fit than snug\n",
            "loose, from 1 print",
            "snug at 10 mm: draw +0.05 mm per side",
        ],
    );
    let told = parsed(&chosen("0.1", &["--json"]).1);
    assert_eq!(told["ok"], false);
    let own = &told["chosen_gap"];
    assert_eq!(own["verdict"], "gives_another_fit");
    assert_eq!(
        (&own["per_side_mm"], &own["want"]),
        (&json!(0.1), &json!("snug"))
    );

    // one that nobody tried gets a coupon around it
    let (exit, text) = chosen("0.03", &[]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "no print tells whether it gives snug",
            "--steps=-0.03,0,0.03,0.06,0.09 --per-side",
        ],
    );
}

#[test]
fn sizes_that_disagree_give_no_gap_between_them() {
    let folder = with_two_sizes("fit-between");
    let (exit, text) = asked(&folder, "pin-in-hole", "7", &["--want", "snug"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "snug at 7 mm: uncertain.",
            "4 mm and 10 mm do not support the same answer",
            "to find out: feruscad fit coupon --kind pin-in-hole --size 7 --steps=",
            "--per-side",
        ],
    );
    assert!(!text.contains("draw "), "{text}");
    let told = parsed(&asked(&folder, "pin-in-hole", "7", &["--json"]).1);
    assert_eq!(told["ok"], false);
    assert_eq!(told["answers"].as_array().unwrap().len(), 4);
    for own in told["answers"].as_array().unwrap() {
        assert_ne!(own["status"], "supported", "{own}");
        assert_eq!(own.pointer("/answer/recommended"), None, "{own}");
    }

    let (exit, text) = asked(&folder, "pin-in-hole", "12", &["--want", "snug"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["outside of the tried sizes from 4 to 10 mm"]);
}

#[test]
fn a_print_of_another_setup_or_kind_does_not_answer() {
    let folder = with_two_sizes("fit-setup");
    let (exit, text) = asked(&folder, "tab-in-slot", "4", &["--want", "snug"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["No print of this setup, kind and orientation"]);
    let sideways = ["--want", "snug", "--orientation", "sideways"];
    assert_eq!(asked(&folder, "pin-in-hole", "4", &sideways).0, 1);

    let mut other = SETUP;
    other[13] = "225";
    let query = ["fit", "query", "--kind", "pin-in-hole", "--size", "4"];
    let (exit, text) = folder.told(&[&query[..], &other].concat());
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["2 prints of this kind differ only in the temperature"],
    );

    // the profile is a part of the setup, so an edit of it starts anew
    fs::write(folder.0.join("printer.json"), PRINTER.replace("200", "210")).unwrap();
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &[]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["differ only in the profile digest"]);
}

#[test]
fn an_empty_log_answers_nothing_and_a_missing_one_is_an_error() {
    let folder = with_printer("fit-empty");
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &["--want", "snug"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["there is no fit-log.jsonl here yet", "feruscad fit coupon"],
    );
    let (exit, text) = asked(&folder, "pin-in-hole", "4", &["--log", "other.jsonl"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["other.jsonl is not there"]);
}

const SEATED: &str = r#"
/// How the lid goes onto the base
input fit: Fit = .Sliding

fn build() -> Result<Design> {
    let base = part("base", box(width: 20mm, depth: 20mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?)?
    let lid = part("lid", box(width: 20mm, depth: 20mm, height: 5mm, center: (0mm, 0mm, 7.5mm))?)?
    design(parts: [base, lid], fits: [FITS])
}
"#;

#[test]
fn a_check_tells_how_walls_that_meet_are_drawn() {
    let line = "/// How the lid goes onto the base\ninput fit: Fit = .Sliding\n";
    let seated = SEATED.replace(line, "");
    let seated = seated.replace("FITS", "line_to_line(base, lid)?");
    let apart = seated.replace("7.5mm", "7.55mm");
    let files = [("seated.fcad", &*seated), ("apart.fcad", &*apart)];
    let folder = Folder::new("fit-check", &files);
    let (exit, text) = folder.told(&["check", "seated.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["line-to-line (0)", "0 mm per side, 0 mm total"]);
    // this fit takes nothing from the printer
    assert!(!text.contains("feruscad fit"), "{text}");
    let (exit, text) = folder.told(&["check", "apart.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["0.05"]);

    let told = parsed(&folder.told(&["check", "seated.fcad", "--json"]).1);
    assert_eq!(told["fit_note"], Value::Null);
    let answers = told["report"]["answers"].as_array().unwrap();
    let designed = answers.iter().find_map(|own| own["designed"].as_object());
    assert_eq!(designed.unwrap()["relation"], "line_to_line");
}

#[test]
fn a_check_points_at_trials_for_gaps_that_nobody_measured() {
    let classes = SEATED.replace("FITS", "fit_of(base, lid, fit, pulled: Z * GAP)?");
    let classes = classes.replace("GAP", "0.2mm");
    let folder = Folder::new(
        "fit-note",
        &[("lid.fcad", &classes), ("printer.json", PRINTER)],
    );
    let (exit, text) = folder.told(&["check", "lid.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "note nobody measured the gap for sliding",
            "`feruscad fit coupon`",
        ],
    );

    recorded(&folder, "p-1", "4", "pin-in-hole", &[("0", "snug")]);
    let told = parsed(&folder.told(&["check", "lid.fcad", "--json"]).1);
    let note = told["fit_note"].as_str().unwrap();
    assert_has(note, &["fit-log.jsonl", "`feruscad fit query`"]);

    let measured = PRINTER.replace(
        r#""version": 1,"#,
        r#""version": 1, "fits_mm": {"sliding": {"value": 0.2, "source": "measured"}},"#,
    );
    let folder = Folder::new(
        "fit-known",
        &[("lid.fcad", &classes), ("printer.json", &measured)],
    );
    let (exit, text) = folder.told(&["check", "lid.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert!(!text.contains("nobody measured"), "{text}");
}

#[test]
fn the_guide_and_the_calls_find_every_step() {
    let folder = Folder::new("fit-guide", &[]);
    for (topic, wanted) in [
        ("line_to_line", "line_to_line("),
        ("line to line", "line_to_line("),
        ("fit coupon", "feruscad fit coupon"),
        ("fit record", "feruscad fit record"),
        ("fit query", "feruscad fit query"),
    ] {
        for command in ["guide", "calls"] {
            let (exit, text) = folder.told(&[command, topic]);
            assert_eq!(exit, 0, "{command} {topic}: {text}");
            assert_has(&text, &[wanted]);
        }
        let words: Vec<_> = ["guide"].into_iter().chain(topic.split(' ')).collect();
        let (exit, text) = folder.told(&words);
        assert_eq!(exit, 0, "{topic}: {text}");
        assert_has(&text, &["feedback.md#"]);
    }
}
