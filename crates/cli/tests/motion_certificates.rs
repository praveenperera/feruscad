//! Continuous motion certificates through the language and command

#[path = "shared/folder.rs"]
mod folder;

use feruscad::motion_certificate::{Certificate, verify};
use feruscad_check::MAX_TEXT_BYTES;
use folder::{Folder, assert_has};
use serde::Deserialize;
use serde_json::value::RawValue;

const MODEL: &str = r#"
fn build() -> Result<Design> {
    let arm = part("arm", box(width: 4mm, depth: 4mm, height: 4mm, center: (8mm, 0mm, 2mm))?)?
    let guide = part("guide", box(width: 4mm, depth: 4mm, height: 4mm, center: (8mm, 8mm, 2mm))?)?
    let clearance = MOTION
    design(parts: [arm, guide], requirements: [clearance])
}
"#;

const SLIDE: &str =
    "slide_clearance(moving: arm, still: guide, along: X, from: 0mm, to: 10mm, gap: 3mm)?";
const TURN: &str =
    "turn_clearance(moving: arm, still: guide, around: Z, from: -80deg, to: 10deg, gap: 1mm)?";

#[derive(Deserialize)]
struct Output<'a> {
    #[serde(borrow)]
    motion_certificates: Vec<Motion<'a>>,
}

#[derive(Deserialize)]
struct Motion<'a> {
    status: &'a str,
    certificate: &'a RawValue,
}

#[test]
fn cli_proofs_round_trip_through_json() {
    for (name, motion) in [("certify-slide", SLIDE), ("certify-turn", TURN)] {
        let model = MODEL.replace("MOTION", motion);
        let folder = Folder::new(name, &[("motion.fcad", &model)]);
        let (exit, output) = folder.told(&["check", "motion.fcad", "--certify-motion", "--json"]);
        assert_eq!(exit, 0, "{output}");
        let json: serde_json::Value = serde_json::from_str(&output).unwrap();
        let coverage = &json["report"]["procedure_coverage"];
        assert_eq!(coverage["motion_certificates_requested"], 1);
        assert_eq!(coverage["motion_certificates_verified"], 1);
        assert_eq!(coverage["has_assembly_order"], false);
        let output: Output<'_> = serde_json::from_str(&output).unwrap();
        let [motion] = output.motion_certificates.as_slice() else {
            panic!("expected one motion");
        };
        assert_eq!(motion.status, "certified");
        let bytes = motion.certificate.get().as_bytes();
        let mut certificate: Certificate = serde_json::from_slice(bytes).unwrap();
        assert!(verify(&certificate));
        certificate.pairs[0].spans.clear();
        assert!(!verify(&certificate));
    }
}

#[test]
fn clearance_certification_is_opt_in_and_refuses_an_unproven_gap() {
    let model = MODEL.replace("MOTION", &SLIDE.replace("3mm", "4mm"));
    let folder = Folder::new("certify-limit", &[("motion.fcad", &model)]);
    let (exit, output) = folder.told(&["check", "motion.fcad", "--json"]);
    assert_eq!(exit, 0, "{output}");
    let json: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(json.get("motion_certificates").is_none());
    assert_eq!(
        json["report"]["procedure_coverage"]["motion_certificates_requested"],
        0
    );
    let (exit, output) = folder.told(&["check", "motion.fcad", "--certify-motion"]);
    assert_eq!(exit, 1, "{output}");
    assert_has(
        &output,
        &["motion not_clear", "motion clearance was not certified"],
    );
}

#[test]
fn a_pin_slides_inside_a_slot() {
    let model = r#"
fn build() -> Result<Design> {
    let stock = box(width: 12mm, depth: 12mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let slot = box(width: 6mm, depth: 12mm, height: 8mm, center: (0mm, 2mm, 2mm))?
    let guide = part("guide", stock.cut(slot)?)?
    let pin = part("pin", regular(sides: 64, across: 2 * 1.5mm * cos(180deg / 64))?.extrude(2mm)?.moved((0mm, 0mm, 1mm))?, least_contact: 7mm2)?
    let motion = slide_clearance(moving: pin, still: guide, along: Y, from: 0mm, to: 3mm, gap: 1mm)?
    design(parts: [pin, guide], requirements: [motion])
}
"#;
    let folder = Folder::new("slot-motion", &[("slot.fcad", model)]);
    let (exit, data) = folder.told(&["check", "slot.fcad", "--certify-motion", "--json"]);
    assert_eq!(exit, 0, "{data}");
    let out: Output<'_> = serde_json::from_str(&data).unwrap();
    let c: Certificate =
        serde_json::from_str(out.motion_certificates[0].certificate.get()).unwrap();
    assert!(verify(&c));
    let mut broken = c.clone();
    let pin = c.claim.parts.iter().find(|p| p.name == "pin").unwrap();
    assert_eq!(pin.vertices.len(), 128);
    assert!(pin.partition.is_none());
    assert_eq!(c.pairs.len(), 28);
    let cover = broken
        .claim
        .parts
        .iter_mut()
        .find(|p| p.name == "guide")
        .unwrap()
        .partition
        .as_mut()
        .unwrap();
    assert!(cover.hulls.len() > 1);
    cover.hulls[0][0] = cover.hulls[1][0];
    assert!(!verify(&broken));
    let mut missing = c.clone();
    missing
        .claim
        .parts
        .iter_mut()
        .find(|p| p.name == "guide")
        .unwrap()
        .partition
        .as_mut()
        .unwrap()
        .hulls
        .pop();
    assert!(!verify(&missing));
    let mut missing = c;
    missing.pairs.pop();
    assert!(!verify(&missing));
}

#[test]
fn the_second_leg_starts_at_the_first_legs_end() {
    let json = r#"{
        "range":[0,1],"gap":0.1,
        "parts":[{"name":"pin","vertices":[[0,0,0],[1,1,1]],"track":{"kind":"still"}},
                 {"name":"stop","vertices":[[4,0,4],[5,1,5]],"track":{"kind":"still"}}],
        "segments":[{"range":[0,0.4],"tracks":[{"kind":"slide","direction":[1,0,0],"ratio":4},{"kind":"still"}]},
                    {"range":[0.4,1],"tracks":[{"kind":"slide","direction":[0,0,1],"ratio":2},{"kind":"still"}]}]
    }"#;
    let collision = json.replace("\"ratio\":2", "\"ratio\":8");
    let folder = Folder::new(
        "path-motion",
        &[("path.json", json), ("blocked.json", &collision)],
    );
    let (exit, data) = folder.told(&["certify-motion", "path.json"]);
    assert_eq!(exit, 0, "{data}");
    let mut c: Certificate = serde_json::from_str(&data).unwrap();
    assert!(verify(&c));
    c.claim.segments[1].range[0] = 0.41;
    assert!(!verify(&c));
    c.claim.segments[1].range[0] = 0.4;
    c.claim.segments.pop();
    assert!(!verify(&c));
    let mut c: Certificate = serde_json::from_str(&data).unwrap();
    c.claim = serde_json::from_str(&collision).unwrap();
    assert!(!verify(&c));
    assert_eq!(folder.told(&["certify-motion", "blocked.json"]).0, 1);
}

#[test]
fn contact_replays_against_both_triangles() {
    use feruscad_check::motion_certificate::{Contact, ContactWitness, Witness, verify_contact};
    fn points(c: &mut Contact) -> &mut [Witness; 2] {
        let ContactWitness::Points(points) = &mut c.witnesses else {
            panic!("expected points")
        };
        points
    }
    let json = r#"{"surfaces":[[[[0,0,0],[4,0,0],[0,4,0]]],[[[1,1,0.125],[2,1,0.125],[1,2,0.125]]]],"target_gap":0.13}"#;
    let folder = Folder::new("contact-motion", &[("rest.json", json)]);
    let (exit, data) = folder.told(&["certify-motion", "rest.json"]);
    assert_eq!(exit, 0, "{data}");
    let c: Contact = serde_json::from_str(&data).unwrap();
    assert!(verify_contact(&c));
    let changes: [fn(&mut Contact); 4] = [
        |c| points(c)[0].triangle = 1,
        |c| points(c)[1].point[0] += 0.1,
        |c| points(c)[0].weights = [-1., 1., 1.],
        |c| c.target_gap = 0.12,
    ];
    for change in changes {
        let mut forged = c.clone();
        change(&mut forged);
        assert!(!verify_contact(&forged));
    }
}

#[test]
fn standalone_file_errors_exit_two() {
    let folder = Folder::new("motion-read", &[]);
    for path in ["missing.json", "."] {
        assert_eq!(folder.told(&["certify-motion", path]).0, 2);
    }
}

#[test]
fn standalone_accepts_json_output() {
    let json =
        r#"{"surfaces":[[[[0,0,0],[4,0,0],[0,4,0]]],[[[1,1,0],[2,1,0],[1,2,0]]]],"target_gap":0}"#;
    let folder = Folder::new("motion-json", &[("contact.json", json)]);
    let (exit, data) = folder.told(&["certify-motion", "contact.json", "--json"]);
    assert_eq!(exit, 0, "{data}");
    assert!(feruscad_check::motion_certificate::verify_contact(
        &serde_json::from_str(&data).unwrap()
    ));
}

#[test]
fn malformed_contact_reports_the_contact_field() {
    let folder = Folder::new(
        "motion-malformed",
        &[("bad.json", r#"{"surfaces":[[],[]]}"#)],
    );
    let (exit, data) = folder.told(&["certify-motion", "bad.json"]);
    assert_eq!(exit, 1);
    assert_has(&data, &["contact", "target_gap"]);
}

#[test]
fn standalone_refuses_a_proof_one_byte_over_the_checker_limit() {
    let folder = Folder::new("motion-size", &[]);
    let request = r#"{"range":[0,1],"gap":1,"parts":[
        {"name":"a","vertices":[[0,0,0]],"track":{"kind":"still"}},
        {"name":"b","vertices":[[0,0,2]],"track":{"kind":"still"}}]}"#;
    let run = |extra: usize| {
        let data = request.replace("\"a\"", &format!("\"a{}\"", "x".repeat(extra)));
        std::fs::write(folder.0.join("claim.json"), data).unwrap();
        folder.told(&["certify-motion", "claim.json"])
    };
    let (exit, small) = run(0);
    assert_eq!(exit, 0, "{small}");
    let room = MAX_TEXT_BYTES - small.len();
    let (exit, proof) = run(room);
    assert_eq!(exit, 0);
    assert_eq!(proof.len(), MAX_TEXT_BYTES);
    let (exit, error) = run(room + 1);
    assert_eq!(exit, 1);
    let error: serde_json::Value = serde_json::from_str(&error).unwrap();
    assert_eq!(error["status"], "unsupported");
    assert!(
        error["reason"]
            .as_str()
            .unwrap()
            .contains(&MAX_TEXT_BYTES.to_string())
    );
    assert!(error.get("claim").is_none());
}
