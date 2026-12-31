//! Puts mistakes into a copy of the code or of the proof, one after the other. A test, Kani or Lean
//! has to find each, for the right reason
//!
//! `cargo run --bin faults [WORD]` plants those with `WORD` in their name

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};
use std::{env, fs, io};

/// What has to find a mistake
#[derive(Clone, Copy)]
enum Finder {
    /// A test in the crate `feruscad`
    Sdk(&'static str),
    /// A test of this folder, with the file that it is in
    Here(&'static str, &'static str),
    /// The proof in `lean`
    Lean,
    /// This proof with Kani in `rounding`
    Kani(&'static str),
}

struct Fault {
    /// What is wrong
    name: &'static str,
    /// The file, from the folder of the Rust workspace
    file: &'static str,
    /// A text that the file has once
    right: &'static str,
    wrong: &'static str,
    finder: Finder,
    /// What has to be said when it is found, so that nothing else counts as finding it
    says: &'static str,
}

const JUDGE: &str = "crates/feruscad/src/checks/file.rs";
const PROOF: &str = "proofs/geometry/files/lean/Files.lean";
const ANSWERS: Finder = Finder::Sdk("what_the_judge_does_not_know_never_passes");
const PACKAGE: Finder = Finder::Here(
    "read_back",
    "the_parts_of_a_3mf_file_are_those_of_the_stl_files",
);

const fn rounding(name: &'static str, wrong: &'static str, proof: &'static str) -> Fault {
    Fault {
        name,
        file: "crates/kernel/src/in_file.rs",
        right: "    x as f32 + 0.0\n",
        wrong,
        finder: Finder::Kani(proof),
        says: "Failed Checks: assertion failed: (is - was).abs() <= half",
    }
}

/// None of them was ever in the code
const FAULTS: &[Fault] = &[
    Fault {
        name: "a file whose outer side nobody could tell is closed",
        file: JUDGE,
        right: "flat.is_err() || inside_out.is_err()",
        wrong: "flat.is_err()",
        finder: ANSWERS,
        says: "left: true\n right: false",
    },
    Fault {
        name: "triangles that nobody compared do not cross",
        file: JUDGE,
        right: "why.filter(|_| sum == 0)",
        wrong: "why.filter(|_| sum > 0)",
        finder: ANSWERS,
        says: "left: true\n right: false",
    },
    Fault {
        name: "a 3MF file holds three decimals",
        file: "crates/feruscad/src/print/threemf.rs",
        right: "<vertex x=\\\"{x:?}\\\"",
        wrong: "<vertex x=\\\"{x:.3}\\\"",
        finder: PACKAGE,
        says: "is over",
    },
    Fault {
        name: "rounding goes to the next number up",
        file: "crates/kernel/src/in_file.rs",
        right: "    x as f32 + 0.0\n",
        wrong: "    (x as f32).next_up() + 0.0\n",
        finder: Finder::Here("numbers", "rounding_is_as_the_proof_about_walls_says"),
        says: "not the nearest: ",
    },
    rounding(
        "rounding loses a bit below 256 mm",
        "    let y = x as f32 + 0.0;
    if (128.0..256.0).contains(&x.abs()) { f32::from_bits(y.to_bits() & !1) } else { y }\n",
        "proofs::a_number_up_to_256_moves_by_half_a_step_there",
    ),
    rounding(
        "rounding loses a bit below 2048 mm",
        "    let y = x as f32 + 0.0;
    if (1024.0..2048.0).contains(&x.abs()) { f32::from_bits(y.to_bits() & !1) } else { y }\n",
        "proofs::a_number_up_to_2048_moves_by_half_a_step_there",
    ),
    rounding(
        "a number far out is cut off and not rounded",
        "    ((x * 128.0).trunc() / 128.0) as f32 + 0.0\n",
        "proofs::a_number_that_a_file_may_hold_moves_by_half_a_step_there",
    ),
    Fault {
        name: "files round points in meters",
        file: "crates/kernel/src/in_file/joined.rs",
        right: ".map(point_in_file).collect();",
        wrong: ".map(|p| point_in_file(p * 0.001) * 1000.0).collect();",
        finder: Finder::Here("numbers", "a_file_holds_the_points_that_the_proof_is_about"),
        says: "at 0 mm",
    },
    Fault {
        name: "nobody hears that shared material was not looked for",
        file: JUDGE,
        right: "Some(of.unclear(Subject::Overlap, text))",
        wrong: "(pieces > 1).then(|| of.unclear(Subject::Overlap, text))",
        finder: ANSWERS,
        says: "left: true\n right: false",
    },
    Fault {
        name: "gaps are measured on points that nobody rounded",
        file: JUDGE,
        right: "let lying = Triangles::new(made.points, made.triangles)?.to_solid()?;",
        wrong: "let (lying, _) = (Solid::clone(&piece.lying), (made, Triangles::new));",
        finder: Finder::Sdk("what_is_measured_has_the_points_of_the_file"),
        says: "at 0 mm",
    },
    Fault {
        name: "a wall loses only what one of its sides moves",
        file: PROOF,
        right: "(at3 d' e' f' w) (size + 2 * off))\n    ∧",
        wrong: "(at3 d' e' f' w) (size + off))\n    ∧",
        finder: Finder::Lean,
        says: "`grind` has failed",
    },
    Fault {
        name: "a corner far out moves a little less",
        file: PROOF,
        right: "677/100000 * (677/100000) := by decide +kernel\n",
        wrong: "676/100000 * (676/100000) := by decide +kernel\n",
        finder: Finder::Lean,
        says: "≤ 676 / 100000 * (676 / 100000)",
    },
];

#[derive(Debug, PartialEq)]
enum Verdict {
    Passed,
    Found,
    Unexpected,
}

impl Fault {
    fn verdict(&self, success: bool, text: &str) -> Verdict {
        let Finder::Kani(proof) = self.finder else {
            return if success {
                Verdict::Passed
            } else if text.contains(self.says) {
                Verdict::Found
            } else {
                Verdict::Unexpected
            };
        };

        // One complete run of the named proof. The same assertion can fail on several axes.
        let mut checked = false;
        let mut failed = false;
        let mut result = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with("error:") || line.starts_with("error[") {
                return Verdict::Unexpected;
            }
            if let Some(name) = line.strip_prefix("Checking harness ") {
                if checked || name.trim_end_matches('.') != proof {
                    return Verdict::Unexpected;
                }
                checked = true;
            } else if line.starts_with("Failed Checks:") {
                if !checked || line != self.says {
                    return Verdict::Unexpected;
                }
                failed = true;
            } else if let Some(status) = line.strip_prefix("VERIFICATION:- ") {
                if !checked || result.replace(status).is_some() {
                    return Verdict::Unexpected;
                }
            }
        }
        match (success, result, failed) {
            (true, Some("SUCCESSFUL"), false) => Verdict::Passed,
            (false, Some("FAILED"), true) => Verdict::Found,
            _ => Verdict::Unexpected,
        }
    }
}

fn said(out: &Output) -> String {
    let text = [&out.stdout, &out.stderr].map(|t| String::from_utf8_lossy(t));
    text.concat()
}

/// A copy of the workspace, where mistakes do no harm
struct Copy {
    rust: PathBuf,
    built: PathBuf,
}

impl Copy {
    /// Takes all files of the workspace that git knows or would know
    fn new() -> io::Result<Self> {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let whole = here.join("../../..").canonicalize()?;
        let scratch = whole.join("target/files-faults");
        let rust = scratch.join("copy");
        if rust.exists() {
            fs::remove_dir_all(&rust)?;
        }
        let out = Command::new("git")
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .current_dir(&whole)
            .output()?;
        for name in said(&out).split_terminator('\0') {
            let (from, to) = (whole.join(name), rust.join(name));
            // a file that was deleted and not committed is still listed
            if from.is_file() {
                fs::create_dir_all(to.parent().unwrap_or(&rust))?;
                fs::copy(from, to)?;
            }
        }
        Ok(Self {
            rust,
            built: scratch.join("built"),
        })
    }

    /// Whether nothing is wrong, and all that was said
    fn look(&self, finder: Finder) -> io::Result<(bool, String)> {
        let here = self.rust.join("proofs/geometry/files");
        let mut cargo = Command::new("cargo");
        cargo.arg("test").env("CARGO_TARGET_DIR", &self.built);
        let test = match finder {
            Finder::Sdk(test) => {
                cargo.args(["-p", "feruscad", "--lib"]);
                cargo.current_dir(&self.rust);
                test
            }
            Finder::Here(file, test) => {
                cargo.args(["--test", file]).current_dir(here);
                test
            }
            Finder::Kani(proof) => {
                let out = Command::new("cargo")
                    .args(["kani", "--lib", "--harness", proof])
                    .env("CARGO_TARGET_DIR", self.built.join("kani"))
                    .current_dir(here.join("rounding"))
                    .output()?;
                return Ok((out.status.success(), said(&out)));
            }
            Finder::Lean => {
                let out = Command::new("lake")
                    .arg("build")
                    .env("LEAN_NUM_THREADS", "2")
                    .current_dir(here.join("lean"))
                    .output()?;
                return Ok((out.status.success(), said(&out)));
            }
        };
        let out = cargo.args(["--", test]).output()?;
        let text = said(&out);
        // a build that fails or a test that is gone finds nothing
        if !text.contains("running 1 test") {
            return Err(io::Error::other(format!("`{test}` did not run:\n{text}")));
        }
        Ok((out.status.success(), text))
    }

    /// What went wrong when nothing found the mistake
    fn plant(&self, fault: &Fault) -> io::Result<Option<String>> {
        let file = self.rust.join(fault.file);
        let text = fs::read_to_string(&file)?;
        let times = text.matches(fault.right).count();
        if times != 1 {
            return Ok(Some(format!("its text is there {times} times")));
        }
        // what fails anyway finds nothing
        let (success, said) = self.look(fault.finder)?;
        if fault.verdict(success, &said) != Verdict::Passed {
            return Ok(Some(format!("it fails without a mistake:\n{said}")));
        }
        fs::write(&file, text.replacen(fault.right, fault.wrong, 1))?;
        let looked = self.look(fault.finder);
        fs::write(&file, text)?;
        let (success, said) = looked?;
        Ok(match fault.verdict(success, &said) {
            Verdict::Passed => Some("nothing found it".into()),
            Verdict::Found => None,
            Verdict::Unexpected => Some(format!("unexpected result:\n{said}")),
        })
    }
}

fn main() -> io::Result<ExitCode> {
    let word = env::args().nth(1).unwrap_or_default();
    let copy = Copy::new()?;
    let wanted: Vec<&Fault> = FAULTS.iter().filter(|f| f.name.contains(&word)).collect();
    let mut found = 0;
    for fault in &wanted {
        match copy.plant(fault)? {
            None => {
                found += 1;
                println!("found: {}", fault.name);
            }
            Some(why) => println!("MISSED: {}: {why}", fault.name),
        }
    }
    println!("{found} of {} mistakes were found", wanted.len());
    let is_done = found == wanted.len() && found > 0;
    Ok(if is_done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use feruscad_kernel::{point_in_file, v3};

    use super::{FAULTS, Finder, Verdict};

    /// Find each midpoint from adjacent file numbers, independently of the proof's formula.
    #[test]
    fn the_last_half_step_is_attained_on_both_sides_of_zero() {
        for (end, half) in [(256_f32, 1.0 / 131_072.0), (2048_f32, 1.0 / 16_384.0)] {
            let low = f64::from(end.next_down());
            let high = f64::from(end);
            let mid = (low + high) / 2.0;
            assert_eq!(mid - low, half);
            assert_eq!(high - mid, half);
            for (x, expected) in [
                (low, low),
                (mid.next_down(), low),
                (mid, high),
                (mid.next_up(), high),
                (high, high),
            ] {
                for sign in [-1.0, 1.0] {
                    let at = |a: f64| v3(sign * a, -sign * a, sign * a);
                    let there = point_in_file(at(x));
                    assert_eq!(there, at(expected));
                    let moved = (there.x - sign * x).abs();
                    if x == mid {
                        assert_eq!(moved, half);
                    } else {
                        assert!(moved < half);
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_expected_rounding_failure_counts() {
        let check = "Failed Checks: assertion failed: (is - was).abs() <= half";
        for far in [256, 2048] {
            let name = format!("rounding loses a bit below {far} mm");
            let fault = FAULTS.iter().find(|f| f.name == name).unwrap();
            let Finder::Kani(proof) = fault.finder else {
                panic!("{name} needs Kani");
            };
            let wanted = format!("a_number_up_to_{far}_moves_by_half_a_step_there");
            assert_eq!(proof, format!("proofs::{wanted}"));
            let start = format!("Checking harness {proof}...");
            let clean = format!("{start}\nVERIFICATION:- SUCCESSFUL");
            let failed = format!("{start}\n{check}\nVERIFICATION:- FAILED");
            assert_eq!(fault.verdict(true, &clean), Verdict::Passed);
            assert_eq!(fault.verdict(false, &failed), Verdict::Found);
            assert_eq!(fault.verdict(true, &failed), Verdict::Unexpected);
            assert_eq!(fault.verdict(true, ""), Verdict::Unexpected);
            assert_eq!(fault.verdict(true, &start), Verdict::Unexpected);
            for text in [
                String::new(),
                format!("error: could not compile\n{check}"),
                format!("{start}\n{check}"),
                failed.replace(proof, "proofs::another"),
                failed.replace(check, "Failed Checks: unwinding assertion"),
                format!("{failed}\nFailed Checks: overflow"),
                format!("{clean}\n{failed}"),
                format!("{failed}\nerror[E0308]: mismatched types"),
            ] {
                assert_eq!(fault.verdict(false, &text), Verdict::Unexpected, "{text}");
            }
        }
    }

    /// Planting them takes minutes, so most runs leave it out. This tells at once that the code has
    /// moved on and a mistake has to follow it
    #[test]
    fn every_mistake_still_has_one_place_in_the_code() {
        let rust = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let lost: Vec<String> = FAULTS
            .iter()
            .filter_map(|f| {
                let text = fs::read_to_string(rust.join(f.file)).expect(f.file);
                let times = text.matches(f.right).count();
                (times != 1).then(|| format!("{}: {times} times", f.name))
            })
            .collect();
        assert_eq!(lost, [""; 0]);
        assert_eq!(FAULTS.len(), 12);
    }
}
