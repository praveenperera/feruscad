use std::{fs, path::Path, process::Command};

use color_eyre::Result;
use serde_json::{Value, json};

fn run(out: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_feruscad-fidelity"));
    command.arg("--out").arg(out);
    command
}

#[test]
fn inspect_every_route_then_compare_against_stricter_results() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    assert!(run(out).status()?.success());
    let saved = fs::read(out.join("scorecard.json"))?;
    let mut card: Value = serde_json::from_slice(&saved)?;
    let sources = card["sources"].as_object().unwrap();
    assert_eq!(sources.len(), 16);
    let rows = card["rows"].as_object().unwrap();
    assert_eq!(rows.len(), 214);
    for (id, row) in rows {
        assert!(row["Ok"]["bytes"].as_u64().unwrap_or(0) > 0, "{id}: {row}");
        assert!(row["Ok"]["readback"]["Ok"].is_object(), "{id}: {row}");
        let issues = row["Ok"]["issues"].as_array().unwrap();
        // the STEP reader at this revision imports only the dominant body color
        for issue in issues {
            let known = match id.as_str() {
                "bracket/ap214" | "bracket/ap242" => issue == "color",
                "bracket/ap214-to-glb" | "bracket/ap242-to-glb" => {
                    issue == "color" || issue == "silent:color"
                }
                _ => false,
            };
            assert!(known, "{id}: {row}");
        }
    }
    assert_eq!(rows["bracket/3mf"]["Ok"]["readback"]["Ok"]["bodies"], 2);
    assert_eq!(
        rows["bracket/glb"]["Ok"]["readback"]["Ok"]["names"],
        json!(["bracket", "bracket"])
    );
    assert_eq!(rows["block/stl"]["Ok"]["readback"]["Ok"]["volume"], 480.);
    assert_eq!(
        rows["block/fcstd-history"]["Ok"]["readback"]["Ok"]["features"],
        1
    );
    assert_eq!(
        rows["block/fcstd-fixed"]["Ok"]["readback"]["Ok"]["faces"],
        6
    );
    assert_eq!(rows["void/iges"]["Ok"]["readback"]["Ok"]["shells"], 2);
    assert_eq!(
        rows["panel/dxf-to-svg-to-dxf"]["Ok"]["readback"]["Ok"]["closed"],
        2
    );
    assert_eq!(
        rows["panel/svg-to-dxf-to-svg"]["Ok"]["readback"]["Ok"]["open"],
        1
    );
    let transfers = rows["bracket/ap242-to-stl"]["Ok"]["transfers"]
        .as_array()
        .unwrap();
    assert!(
        transfers
            .iter()
            .any(|t| t["property"] == "color" && t["outcome"] == "unsupported")
    );
    // the baseline kept half the accent on the second copy and still reported a color loss
    let bracket = &mut card["rows"]["bracket/ap214"]["Ok"];
    let second = &mut bracket["readback"]["Ok"]["colors"][1];
    let lost_accent = second.get("#FA4080").is_none();
    *second = json!({"#123456": 336., "#FA4080": 40.});
    bracket["issues"] = json!(["color"]);
    let mut previous = card["rows"]["block/stl"].clone();
    previous["Ok"]["issues"] = json!([]);
    card["rows"]["absent/stl"] = previous;
    card["rows"]["block/fcstd-history"]["Ok"]["readback"]["Ok"]["features"] = json!(2);
    card["rows"]["bracket/glb"]["Ok"]["readback"]["Ok"]["mesh_error"] = json!(0.);
    let baseline = out.join("baseline.json");
    fs::write(&baseline, serde_json::to_vec(&card)?)?;
    let compared = run(out).arg("--compare").arg(baseline).output()?;
    let message = String::from_utf8(compared.stderr)?;
    assert!(!compared.status.success());
    assert_eq!(
        message.contains("bracket/ap214 copy 2 lost area of #FA4080"),
        lost_accent,
        "{message}"
    );
    for expected in [
        "absent/stl missing",
        "block/fcstd-history fewer editable features",
        "bracket/glb mesh volume error increased",
    ] {
        assert!(message.contains(expected), "{message}");
    }
    assert_eq!(fs::read(out.join("scorecard.json"))?, saved);
    assert!(fs::read_to_string(out.join("scorecard.md"))?.contains("| iges | 16 | 16 | 16 |"));
    Ok(())
}
