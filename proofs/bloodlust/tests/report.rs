//! What the checker writes is read strictly, and no wrong answer passes

use feruscad_bloodlust::contract::{Allocation, Contract, Service};
use feruscad_bloodlust::expected::{Fault, Outcome, SHIPPED, Unit, controls};
use feruscad_bloodlust::report::{self, Code, ReportError, Requests, UnknownReason};
use feruscad_bloodlust::verdict::{self, Problem};
use serde_json::{Value, json};

fn units() -> Unit {
    SHIPPED[0].unit()
}

fn contract(contract: &Contract) -> Value {
    let kind = match contract.allocation {
        Allocation::Unlimited {} => "unlimited",
        Allocation::NoneStaticOnly {} => "none-static-only",
        _ => unreachable!("no run-time limits here"),
    };
    let mut json = json!({"effects": [], "allocation": {"kind": kind}});
    if let Some(copies) = contract.copies {
        json["copies"] = copies.into();
    }
    if contract.steps {
        json["steps"] = true.into();
    }
    json
}

fn finite(allocations: u64) -> Value {
    let count = |maximum: u64| json!({"kind": "finite", "maximum": maximum});
    json!({"allocations": count(allocations), "copies": count(0), "relocations": count(0)})
}

/// A function that passes, in the shape of schema 3
fn clean(path: &str, declared: &Contract) -> Value {
    let is_static = declared.allocation == Allocation::NoneStaticOnly {};
    json!({
        "path": path,
        "scope": {"kind": "concrete"},
        "declared": contract(declared),
        "check_mode": if is_static { "static-zero-only" } else { "none" },
        "inferred": {"effects": [], "may_allocate": false, "unknowns": []},
        "bounds": {
            "kind": "checked",
            "prefixes": finite(0),
            "returns": finite(0),
            "operations": [],
            "steps": null,
        },
        "rule_hits": {},
        "findings": [],
        "exhaustion": null,
        "verdict": "pass",
    })
}

fn finding(code: &str, violation: Value) -> Value {
    json!({"code": code, "violation": violation, "omitted": 0, "sources": 1, "witnesses": []})
}

/// Makes a function fail as the checker writes it
fn break_with(root: &mut Value, fault: Fault) {
    root["verdict"] = "fail".into();
    match fault {
        Fault::Service(service) => {
            let service = service.to_string();
            root["inferred"]["effects"] = json!([service]);
            let violation = json!({"kind": "forbidden-service", "service": service});
            root["findings"] = json!([finding("BL101", violation)]);
        }
        Fault::Allocation => {
            root["inferred"]["may_allocate"] = true.into();
            root["bounds"]["prefixes"] = finite(1);
            root["bounds"]["returns"] = finite(1);
            let violation = json!({"kind": "potential-allocation"});
            root["findings"] = json!([finding("BL102", violation)]);
        }
        Fault::Unknown(reason) => {
            let unknown = json!({"reason": reason.to_string(), "dimension": "both"});
            root["inferred"]["unknowns"] = json!([unknown]);
            let violation = json!({"kind": "unknown", "unknown": unknown});
            root["findings"] = json!([finding(&reason.code().to_string(), violation)]);
        }
        // these two leave `findings` empty
        Fault::Copies(code) => {
            root["bound_findings"] =
                json!({"copies": code.to_string(), "steps": null, "creation": null});
        }
        Fault::Steps(code) => {
            root["bound_findings"] =
                json!({"copies": null, "steps": code.to_string(), "creation": null});
        }
        Fault::Creation(code) => {
            root["bound_findings"] =
                json!({"copies": null, "steps": null, "creation": code.to_string()});
        }
    }
}

/// A judgement in which everything came out as `unit` expects
fn judged(unit: &Unit) -> Value {
    let mut verdict = "pass";
    let roots: Vec<Value> = unit
        .roots
        .iter()
        .map(|(path, expected)| {
            let mut root = clean(path, &expected.contract);
            if let Outcome::Faults(faults) = &expected.outcome {
                verdict = "fail";
                break_with(&mut root, *faults.first().unwrap());
            }
            root
        })
        .collect();
    json!({
        "result": "complete",
        "schema": 3,
        "report": {
            "schema": 3,
            "run_id": "1",
            "package": unit.package,
            "target": {"kind": "lib", "name": unit.library},
            "compiler_commit": "4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25",
            "host": "x86_64-unknown-linux-gnu",
            "features": [],
            "profile": "dev",
            "rules_version": 7,
            "roots": roots,
            "assumptions": ["panic-machinery"],
            "stats": {},
            "verdict": verdict,
        },
    })
}

fn root<'a>(file: &'a mut Value, path: &str) -> &'a mut Value {
    let roots = file["report"]["roots"].as_array_mut().unwrap();
    roots.iter_mut().find(|r| r["path"] == path).unwrap()
}

/// Lets the verdict of the file follow from those of its functions
fn settle(file: &mut Value) {
    let roots = file["report"]["roots"].as_array().unwrap();
    let passes = roots.iter().all(|r| r["verdict"] == "pass");
    file["report"]["verdict"] = if passes { "pass" } else { "fail" }.into();
}

fn problems(unit: &Unit, file: &Value) -> Vec<(String, Problem)> {
    let roots = report::judgement(&file.to_string(), unit).unwrap();
    verdict::of_judgement(unit, &roots)
}

fn error(unit: &Unit, file: &Value) -> ReportError {
    report::judgement(&file.to_string(), unit).unwrap_err()
}

const SCALED: &str = "crate::unit::scaled";

#[test]
fn expected_judgements_have_no_problems() {
    for unit in SHIPPED.iter().map(|s| s.unit()).chain([controls()]) {
        let file = judged(&unit);
        let roots = report::judgement(&file.to_string(), &unit).unwrap();
        assert_eq!(roots.len(), unit.roots.len());
        assert_eq!(verdict::of_judgement(&unit, &roots), []);
    }
    let roots = report::judgement(&judged(&units()).to_string(), &units()).unwrap();
    assert_eq!(roots[SCALED].requests, Requests::AtMost(0));
}

#[test]
fn a_missing_or_strange_function_is_told() {
    let unit = units();
    let mut file = judged(&unit);
    root(&mut file, SCALED)["path"] = "crate::unit::rounded".into();
    assert_eq!(
        problems(&unit, &file),
        [
            (SCALED.into(), Problem::Missing),
            ("crate::unit::rounded".into(), Problem::Unexpected),
        ]
    );

    let mut file = judged(&unit);
    let twice = root(&mut file, SCALED).clone();
    file["report"]["roots"].as_array_mut().unwrap().push(twice);
    assert!(matches!(error(&unit, &file), ReportError::Repeated(path) if path == SCALED));
}

#[test]
fn a_function_that_breaks_its_contract_is_told() {
    let unit = units();
    let broken = |fault| {
        let mut file = judged(&unit);
        break_with(root(&mut file, SCALED), fault);
        settle(&mut file);
        let all = problems(&unit, &file);
        assert!(all.iter().all(|(path, _)| path == SCALED));
        all.into_iter().map(|(_, p)| p).collect::<Vec<_>>()
    };
    let clock = Fault::Service(Service::Clock);
    assert_eq!(
        broken(clock),
        [
            Problem::Fails([clock].into()),
            Problem::Uses([Service::Clock].into())
        ]
    );
    assert_eq!(
        broken(Fault::Allocation),
        [
            Problem::Fails([Fault::Allocation].into()),
            Problem::Allocates(Requests::AtMost(1))
        ]
    );
    let reason = UnknownReason::InlineAssembly;
    assert_eq!(
        broken(Fault::Unknown(reason)),
        [
            Problem::Fails([Fault::Unknown(reason)].into()),
            Problem::Open([reason].into())
        ]
    );
}

#[test]
fn a_pass_alone_is_not_enough() {
    let unit = units();
    let passes_with = |change: &dyn Fn(&mut Value)| {
        let mut file = judged(&unit);
        change(root(&mut file, SCALED));
        let mut all = problems(&unit, &file);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0).1
    };
    assert_eq!(
        passes_with(&|r| r["bounds"]["prefixes"] = finite(1)),
        Problem::Allocates(Requests::AtMost(1))
    );
    assert_eq!(
        passes_with(&|r| r["bounds"]["returns"] = finite(2)),
        Problem::Allocates(Requests::AtMost(2))
    );
    assert_eq!(
        passes_with(&|r| r["bounds"] = json!({"kind": "unchecked"})),
        Problem::Allocates(Requests::Open)
    );
    let repeated = json!({"kind": "repeated", "recursive": false, "cycle": []});
    assert_eq!(
        passes_with(&|r| r["bounds"]["prefixes"]["allocations"] = repeated.clone()),
        Problem::Allocates(Requests::Open)
    );
    assert_eq!(
        passes_with(&|r| r["inferred"]["effects"] = json!(["fs"])),
        Problem::Uses([Service::Fs].into())
    );
    let unknown = json!([{"reason": "raw-ffi", "dimension": "effects"}]);
    assert_eq!(
        passes_with(&|r| r["inferred"]["unknowns"] = unknown.clone()),
        Problem::Open([UnknownReason::RawFfi].into())
    );
    let generic = json!({"kind": "generic", "through_caller": [{"call": "<T as Clock>::tick"}]});
    assert_eq!(
        passes_with(&|r| r["scope"] = generic.clone()),
        Problem::LeftToCaller(1)
    );
    let weaker = |r: &mut Value| {
        r["declared"]["allocation"]["kind"] = "unlimited".into();
        r["check_mode"] = "none".into();
    };
    assert_eq!(
        passes_with(&weaker),
        Problem::OtherContract(Box::new(Contract::no_services()))
    );
}

#[test]
fn orientation_may_allocate_but_not_use_a_service() {
    const ORIENTATION: &str = "crate::motion_certificate::exact::orientation";
    let unit = SHIPPED[2].unit();
    let mut file = judged(&unit);
    let r = root(&mut file, ORIENTATION);
    r["inferred"]["may_allocate"] = true.into();
    r["bounds"]["prefixes"]["allocations"] =
        json!({"kind": "unknown", "reason": "inline-assembly", "at": {}});
    assert_eq!(problems(&unit, &file), []);

    root(&mut file, ORIENTATION)["inferred"]["effects"] = json!(["env"]);
    assert_eq!(
        problems(&unit, &file),
        [(ORIENTATION.into(), Problem::Uses([Service::Env].into()))]
    );
}

#[test]
fn every_planted_fault_that_passes_is_told() {
    let unit = controls();
    let mut planted: Vec<Fault> = Vec::new();
    for (&path, expected) in &unit.roots {
        let Outcome::Faults(faults) = &expected.outcome else {
            continue;
        };
        let mut file = judged(&unit);
        *root(&mut file, path) = clean(path, &expected.contract);
        assert_eq!(
            problems(&unit, &file),
            [(path.into(), Problem::FalsePass(faults.clone()))]
        );
        planted.extend(faults);
    }
    planted.sort_unstable();
    planted.dedup();
    assert_eq!(
        planted,
        [
            Fault::Service(Service::Stdio),
            Fault::Service(Service::Clock),
            Fault::Allocation,
            Fault::Unknown(UnknownReason::FunctionPointer),
            Fault::Unknown(UnknownReason::DynamicDispatch),
            Fault::Copies(Code::CopyLimit),
            Fault::Steps(Code::UnmeteredCycle),
        ]
    );
}

#[test]
fn a_planted_fault_has_to_be_found_for_its_own_reason() {
    let unit = controls();
    let mut file = judged(&unit);
    let path = "crate::copied_twice";
    let unresolved = Fault::Copies(Code::UnresolvedCall);
    break_with(root(&mut file, path), unresolved);
    let expected = Problem::OtherFaults {
        expected: [Fault::Copies(Code::CopyLimit)].into(),
        found: [unresolved].into(),
    };
    assert_eq!(problems(&unit, &file), [(path.into(), expected)]);
}

#[test]
fn a_false_alarm_on_any_clean_control_is_told() {
    let unit = controls();
    let mut clean = 0;
    for (&path, expected) in &unit.roots {
        if expected.outcome != Outcome::NoHeap {
            continue;
        }
        clean += 1;
        for fault in [
            Fault::Copies(Code::CopyLimit),
            Fault::Steps(Code::UnmeteredCycle),
            Fault::Creation(Code::FreshBudget),
        ] {
            let mut file = judged(&unit);
            break_with(root(&mut file, path), fault);
            assert_eq!(
                problems(&unit, &file),
                [(path.into(), Problem::Fails([fault].into()))]
            );
        }
    }
    assert_eq!(clean, 6);
}

#[test]
fn a_verdict_has_to_follow_from_both_lists_of_findings() {
    let unit = controls();
    for path in [
        "crate::boxed",
        "crate::copied_twice",
        "crate::unchecked_loop",
    ] {
        let mut file = judged(&unit);
        root(&mut file, path)["verdict"] = "pass".into();
        assert!(
            matches!(error(&unit, &file), ReportError::Contradiction { path: p, .. } if p == path)
        );
    }
    // a failure without any finding
    let mut file = judged(&unit);
    root(&mut file, "crate::length")["verdict"] = "fail".into();
    assert!(matches!(
        error(&unit, &file),
        ReportError::Contradiction { .. }
    ));
    // a finding with nothing behind it
    let mut file = judged(&unit);
    root(&mut file, "crate::clock")["inferred"]["effects"] = json!([]);
    assert!(matches!(
        error(&unit, &file),
        ReportError::Contradiction { .. }
    ));
    // a code that belongs to something else
    let mut file = judged(&unit);
    root(&mut file, "crate::clock")["findings"][0]["code"] = "BL102".into();
    assert!(matches!(
        error(&unit, &file),
        ReportError::Contradiction { .. }
    ));
    // the whole file says something else than its functions
    let mut file = judged(&unit);
    file["report"]["verdict"] = "pass".into();
    assert!(matches!(
        error(&unit, &file),
        ReportError::Contradiction { .. }
    ));
}

#[test]
fn a_judgement_of_another_build_is_refused() {
    let unit = units();
    for (field, value) in [
        ("package", json!("feruscad-kernel")),
        ("target", json!({"kind": "bin", "name": "feruscad_units"})),
        ("compiler_commit", json!("0")),
        ("host", json!("aarch64-unknown-linux-gnu")),
        ("features", json!(["extra"])),
        ("profile", json!("release")),
        ("rules_version", json!(8)),
    ] {
        let mut file = judged(&unit);
        file["report"][field] = value;
        assert!(
            matches!(error(&unit, &file), ReportError::OtherBuild { .. }),
            "{field}"
        );
    }
    let mut file = judged(&unit);
    file["schema"] = 4.into();
    let refused = error(&unit, &file);
    assert!(matches!(
        refused,
        ReportError::Schema {
            expected: 3,
            found: 4
        }
    ));
}

#[test]
fn a_file_without_a_judgement_is_refused() {
    let unit = units();
    let failed = json!({"result": "tool-failure", "schema": 3, "message": "the build failed"});
    assert!(
        matches!(error(&unit, &failed), ReportError::ToolFailure(m) if m == "the build failed")
    );
    let other = json!({
        "result": "inventory-mismatch",
        "schema": 3,
        "mismatches": [{"code": "BL301", "path": SCALED}],
        "report": {},
    });
    assert!(matches!(
        error(&unit, &other),
        ReportError::InventoryMismatch(m) if m == "BL301 crate::unit::scaled"
    ));
    // a field that nobody has looked at yet could change what a verdict means
    let mut file = judged(&unit);
    root(&mut file, SCALED)["waived"] = true.into();
    assert!(matches!(error(&unit, &file), ReportError::Json(_)));
    let mut file = judged(&unit);
    root(&mut file, SCALED)
        .as_object_mut()
        .unwrap()
        .remove("findings");
    assert!(matches!(error(&unit, &file), ReportError::Json(_)));
}

fn listed(unit: &Unit) -> Value {
    let roots: Vec<Value> = unit
        .roots
        .iter()
        .map(|(path, expected)| {
            let mut root = contract(&expected.contract);
            root["path"] = (*path).into();
            root
        })
        .collect();
    json!({
        "schema": 1,
        "package": unit.package,
        "target": {"kind": "lib", "name": unit.library},
        "features": [],
        "roots": roots,
    })
}

#[test]
fn an_inventory_has_exactly_the_expected_contracts() {
    let differences = |unit: &Unit, file: &Value| {
        let found = report::inventory(&file.to_string(), unit).unwrap();
        verdict::of_inventory(unit, &found)
    };
    for unit in SHIPPED.iter().map(|s| s.unit()).chain([controls()]) {
        assert_eq!(differences(&unit, &listed(&unit)), []);
    }

    let unit = units();
    let mut file = listed(&unit);
    let roots = file["roots"].as_array_mut().unwrap();
    // in the order of their paths, so `scan_number` is the first
    roots.remove(0);
    // it would need a counting allocator at run time
    roots[0]["allocation"] = json!({"kind": "none"});
    let stricter = Contract {
        allocation: Allocation::None {},
        ..Contract::no_services()
    };
    assert_eq!(
        differences(&unit, &file),
        [
            ("crate::text::scan_number".into(), Problem::Missing),
            (SCALED.into(), Problem::OtherContract(Box::new(stricter))),
        ]
    );
}
