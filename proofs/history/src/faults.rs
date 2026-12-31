//! One mistake at a time. Require a failure at the named property

use std::fs;
use std::path::Path;
use std::process::Command;

use color_eyre::eyre::{Result, ensure};
use tempfile::tempdir;

use super::{home, kani, output, stamps};

struct Change {
    right: &'static str,
    wrong: &'static str,
}

impl Change {
    fn plant(&self, path: &Path) -> Result<String> {
        let original = fs::read_to_string(path)?;
        ensure!(
            original.matches(self.right).count() == 1,
            "no unique {:?} in {}",
            self.right,
            path.display()
        );
        fs::write(path, original.replace(self.right, self.wrong))?;
        Ok(original)
    }
}

struct Rust {
    file: &'static str,
    harness: &'static str,
    change: Change,
    assertion: &'static str,
}

const FORMULA: &str = "history/parametric/formula.rs";
const REBUILD: &str = "history/parametric/rebuild.rs";

const CODE: &[Rust] = &[
    Rust {
        file: "history/parametric/intent.rs",
        harness: "invalidate",
        change: Change {
            right: "Self::Measured => (true, Checker::Rebuild)",
            wrong: "Self::Measured => return self",
        },
        assertion: "stale verdict",
    },
    Rust {
        file: "history/parametric.rs",
        harness: "external",
        change: Change {
            right: "check != Check::Outside",
            wrong: "check == Check::Outside",
        },
        assertion: "outside answer bypassed the check",
    },
    Rust {
        file: FORMULA,
        harness: "cycles",
        change: Change {
            right: "return Err(FormulaError::Circle { names });",
            wrong: "return Ok(());",
        },
        assertion: "cycle accepted",
    },
    Rust {
        file: FORMULA,
        harness: "closure",
        change: Change {
            right: "if found.len() == before",
            wrong: "if found.len() >= before",
        },
        assertion: "missed dependency",
    },
    Rust {
        file: "history/parametric.rs",
        harness: "downstream",
        change: Change {
            right: "|| faces.iter().any(is_moved)",
            wrong: "&& faces.iter().any(is_moved)",
        },
        assertion: "lost downstream item",
    },
    Rust {
        file: "history/parametric/feature.rs",
        harness: "provenance",
        change: Change {
            right: "StepOrigin::Inferred => Self::Inferred",
            wrong: "StepOrigin::Inferred => Self::Authored",
        },
        assertion: "invented authorship",
    },
    Rust {
        file: "history/parametric/output.rs",
        harness: "record_loss",
        change: Change {
            right: "self.all.extend(of.map(",
            wrong: "self.all.extend(of.filter(|_| outcome != Outcome::Unsupported).map(",
        },
        assertion: "lost transfer",
    },
    Rust {
        file: FORMULA,
        harness: "counts",
        change: Change {
            right: "value.fract() != 0. || ",
            wrong: "",
        },
        assertion: "invalid count conversion",
    },
    Rust {
        file: FORMULA,
        harness: "dimensions",
        change: Change {
            right: "a.value.plus(b.value)",
            wrong: "a.value.times(b.value)",
        },
        assertion: "wrong formula dimension",
    },
    Rust {
        file: FORMULA,
        harness: "divisors",
        change: Change {
            right: "a.value.over(b.value)",
            wrong: "a.value.over(if b.value.value == 0.0 { a.value } else { b.value })",
        },
        assertion: "bad divisor excused",
    },
    Rust {
        file: FORMULA,
        harness: "cancellation",
        change: Change {
            right: "largest.max(own)",
            wrong: "own",
        },
        assertion: "wrong cancellation allowance",
    },
    Rust {
        file: REBUILD,
        harness: "relative_slack",
        change: Change {
            right: "ROUNDED: f64 = 1e-12",
            wrong: "ROUNDED: f64 = 1e-6",
        },
        assertion: "wrong relative bound",
    },
    Rust {
        file: "history/ids.rs",
        harness: "fresh_ids",
        change: Change {
            right: ".checked_add(1)",
            wrong: ".checked_add(0)",
        },
        assertion: "reused an id",
    },
    Rust {
        file: "history.rs",
        harness: "fold_child",
        change: Change {
            right: "features.saturating_add(own.0.features)",
            wrong: "features.max(own.0.features)",
        },
        assertion: "wrong child count",
    },
    Rust {
        file: "history.rs",
        harness: "truncate",
        change: Change {
            right: "depth > MOST_DEEP ||",
            wrong: "depth > MOST_DEEP &&",
        },
        assertion: "history escaped bounds",
    },
];

pub fn harnesses() -> Vec<&'static str> {
    CODE.iter().map(|f| f.harness).collect()
}

const MODELS: &[(&str, Change)] = &[
    (
        "declaration_preserved",
        Change {
            right: "| .independentParts, _ => .declared",
            wrong: "| .independentParts, _ => .unchecked",
        },
    ),
    (
        "verdict_lost",
        Change {
            right: "| .invalidated => .invalidated",
            wrong: "| .invalidated => .unchecked",
        },
    ),
    (
        "stays_open",
        Change {
            right: "| .change => after s",
            wrong: "| .change => .measured",
        },
    ),
    (
        "no_cycle",
        Change {
            right: "one {a b} : edge a b",
            wrong: "one {a b} : edge a b ∨ a = b",
        },
    ),
    (
        "keeps",
        Change {
            right: "| [], s => s",
            wrong: "| [], s => fun _ => False",
        },
    ),
    (
        "closure",
        Change {
            right: "Path edge a b → edge b c",
            wrong: "Path edge a b → edge c b",
        },
    ),
    (
        "downstream",
        Change {
            right: "Ordered ((a,b) :: rows)",
            wrong: "Ordered ((b,a) :: rows)",
        },
    ),
    (
        "half_gram",
        Change {
            right: "max (floor * 1000000000000) largest",
            wrong: "max ((floor + 500000) * 1000000000000) largest",
        },
    ),
    (
        "edited",
        Change {
            right: "| .failed => .invalidated",
            wrong: "| .failed => .measured",
        },
    ),
    (
        "no_injection",
        Change {
            right: "| _, _ => none",
            wrong: "| _, _ => some .measured",
        },
    ),
    (
        "ranked",
        Change {
            right: "needs n d → d ∈ done) →",
            wrong: "needs n d → d ∈ n :: done) →",
        },
    ),
    (
        "follows",
        Change {
            right: "s n ∨ (n = b ∧ s a)",
            wrong: "s n ∨ (n = a ∧ s b)",
        },
    ),
    (
        "no_upgrade",
        Change {
            right: "⟨id, o, loss⟩",
            wrong: "⟨id, .authored, loss⟩",
        },
    ),
    (
        "losses_kept",
        Change {
            right: "made ++ notes.filter",
            wrong: "made.take 0 ++ notes.filter",
        },
    ),
    (
        "sound",
        Change {
            right: "if x = y then some x",
            wrong: "if x ≠ y then some x",
        },
    ),
    (
        "count_domain",
        Change {
            right: "lo ≤ whole ∧ whole ≤ hi then",
            wrong: "lo ≤ whole ∧ whole < hi then",
        },
    ),
    (
        "relative_bound",
        Change {
            right: "max (floor * 1000000000000) largest",
            wrong: "max (floor * 1000000000000) (2 * largest)",
        },
    ),
];

fn broken(source: &str, text: &str, name: &str) -> bool {
    text.lines().any(|line| {
        let Some((location, _)) = line.split_once(": error") else {
            return false;
        };
        let Some(row) = location
            .strip_prefix("History.lean:")
            .and_then(|rest| rest.split(':').next()?.parse::<usize>().ok())
        else {
            return false;
        };
        let above = source
            .lines()
            .take(row)
            .filter_map(|l| l.strip_prefix("theorem "))
            .last();
        above.and_then(|l| l.split_whitespace().next()) == Some(name)
    })
}

fn check_coverage(source: &str) -> Result<()> {
    for name in source
        .lines()
        .filter_map(|l| l.strip_prefix("theorem ")?.split_whitespace().next())
    {
        ensure!(
            MODELS.iter().any(|(n, _)| *n == name),
            "no fault for {name}"
        );
    }
    Ok(())
}

pub fn run(root: &Path) -> Result<()> {
    let copy = tempdir()?;
    let dir = copy.path();
    for file in ["History.lean", "lean-toolchain"] {
        fs::copy(home().join("lean").join(file), dir.join(file))?;
    }
    let source = fs::read_to_string(dir.join("History.lean"))?;
    check_coverage(&source)?;
    let mut missed = Vec::new();
    for (theorem, change) in MODELS {
        let path = dir.join("History.lean");
        let original = change.plant(&path)?;
        let (ok, text) = output(Command::new("lean").current_dir(dir).arg("History.lean"))?;
        fs::write(path, original)?;
        if !ok && broken(&source, &text, theorem) {
            println!("found by {theorem}");
        } else {
            missed.push(*theorem);
            eprintln!("expected a failure of {theorem}\n{text}");
        }
    }
    for file in stamps::FILES {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::copy(root.join(file), path)?;
    }
    for fault in CODE {
        let path = dir.join(fault.file);
        let original = fault.change.plant(&path)?;
        let (ok, text) = kani(dir, &[fault.harness])?;
        let found = text
            .lines()
            .filter_map(|l| l.trim().strip_prefix("Failed Checks: "))
            .any(|s| s.contains(fault.assertion));
        fs::write(path, original)?;
        if !ok && text.contains("VERIFICATION:- FAILED") && found {
            println!("found by {}", fault.harness);
        } else {
            missed.push(fault.harness);
            eprintln!("expected {}\n{text}", fault.assertion);
        }
    }
    ensure!(missed.is_empty(), "faults missed by {missed:?}");
    println!("{} mistakes found", CODE.len() + MODELS.len());
    Ok(())
}

#[test]
fn fault_targets_are_unique() -> Result<()> {
    let root = home().join("../../crates/files/src");
    for fault in CODE {
        assert!(stamps::FILES.contains(&fault.file), "{}", fault.file);
        let source = fs::read_to_string(root.join(fault.file))?;
        assert_eq!(
            source.matches(fault.change.right).count(),
            1,
            "{}",
            fault.harness
        );
    }
    let model = fs::read_to_string(home().join("lean/History.lean"))?;
    check_coverage(&model)?;
    for (theorem, change) in MODELS {
        assert_eq!(model.matches(change.right).count(), 1, "{theorem}");
    }
    Ok(())
}
