//! Standalone verifier on serialized claims with no kernel present

use feruscad_check::motion_certificate::{Certificate, Claim, verify_contact, visit};
use std::process::Command;

fn accepts(data: &str) -> bool {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), data).unwrap();
    Command::new(env!("CARGO_BIN_EXE_feruscad-check"))
        .arg("motion")
        .arg(file.path())
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn replay_requires_the_whole_cover_on_both_legs() {
    let claim:Claim=serde_json::from_str(r#"{
        "range":[0,1],"gap":1,
        "parts":[
            {"name":"base","vertices":[[0,0,0],[1,0,0],[1,1,0],[0,1,-1]],"track":{"kind":"still"},
             "partition":{"axis":2,"triangles":[[0,1,2],[0,2,3],[0,3,1],[1,3,2]],"hulls":[[0,2],[1,3]]}},
            {"name":"tool","vertices":[[0,0,5]],"track":{"kind":"still"}}
        ],
        "segments":[
            {"range":[0,0.5],"tracks":[{"kind":"still"},{"kind":"slide","direction":[1,0,0],"ratio":2}]},
            {"range":[0.5,1],"tracks":[{"kind":"still"},{"kind":"slide","direction":[0,0,1],"ratio":-2}]}
        ]}"#).unwrap();
    let mut pairs = vec![];
    assert!(visit(&claim, |job| {
        let span = job.span(job.range, [0., 0., 1.]).unwrap();
        pairs.push(job.pair(vec![span]));
        true
    }));
    let mut c = Certificate { claim, pairs };
    assert!(accepts(&serde_json::to_string(&c).unwrap()));
    c.pairs.remove(2);
    assert!(!accepts(&serde_json::to_string(&c).unwrap()));
}

#[test]
fn replay_rejects_a_different_triangle_and_unknown_fields() {
    let data = r#"{
        "surfaces":[
            [[[0,0,0],[1,0,0],[0,1,0]],[[0,0,-1],[1,0,-1],[0,1,-1]]],
            [[[0,0,0],[1,0,0],[0,1,0]]]
        ],
        "axis":2,"target_gap":0,
        "witnesses":[0,0]}"#;
    assert!(accepts(data));
    assert!(!accepts(&data.replacen(
        "\"witnesses\":[0,0]",
        "\"witnesses\":[1,0]",
        1
    )));
    assert!(!accepts(
        &data.replace("\"axis\"", "\"tolerance\":1,\"axis\"")
    ));
}

#[test]
fn missing_proof_is_a_file_error() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_feruscad-check"))
        .arg("motion")
        .arg(dir.path().join("missing"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
}

#[test]
fn malformed_proof_is_distinct_from_a_rejected_proof() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let replay = |data| {
        std::fs::write(file.path(), data).unwrap();
        Command::new(env!("CARGO_BIN_EXE_feruscad-check"))
            .arg("motion")
            .arg(file.path())
            .output()
            .unwrap()
    };
    let bad = replay("{");
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("JSON"));
    let forged = replay(r#"{"claim":{"parts":[],"range":[0,1],"gap":1},"pairs":[]}"#);
    assert_eq!(forged.status.code(), Some(1));
    assert_eq!(forged.stdout, b"rejected\n");
}

#[test]
fn a_vertex_must_project_onto_a_level_facet_within_the_gap() {
    let data = r#"{
        "surfaces":[[[[0,0,0],[10,0,0],[0,10,0]]],
                    [[[1.3,2.1,0.1],[2.3,2.1,2],[1.3,3.1,3]]]],
        "axis":2,"target_gap":0.1,
        "witnesses":{"triangles":[0,0],"corner":{"second":0}}}"#;
    assert!(accepts(data));
    assert!(accepts(&data.replace("0.1", "0")));
    for (original, forged) in [
        ("1.3,2.1,0.1", "9,2.1,0.1"),
        ("10,0,0", "10,0,-1"),
        ("[0,0,0],[10,0,0],[0,10,0]", "[0,0,0],[0,0,0],[0,0,0]"),
        // subtraction in binary64 would round the extra distance away
        (
            "[0,0,0],[10,0,0],[0,10,0]",
            "[0,0,-1e-20],[10,0,-1e-20],[0,10,-1e-20]",
        ),
        ("2.1,0.1", "2.1,0.10000000000000002"),
        ("\"second\":0", "\"second\":3"),
        ("\"second\":0", "\"first\":0"),
        ("[0,0]", "[1,0]"),
    ] {
        let altered = data.replace(original, forged);
        let proof = serde_json::from_str(&altered).unwrap();
        assert!(!verify_contact(&proof), "{forged}");
        assert!(!accepts(&altered), "{forged}");
    }
}
