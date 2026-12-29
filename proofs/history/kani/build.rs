//! Takes the decisions out of the checked source, including in a fault run

use std::env;
use std::fs;
use std::path::PathBuf;

fn between<'a>(source: &'a str, begin: &str, end: &str) -> &'a str {
    let [(at, _)] = source.match_indices(begin).collect::<Vec<_>>()[..] else {
        panic!("expected one occurrence of {begin:?}")
    };
    source[at..]
        .split_once(end)
        .unwrap_or_else(|| panic!("no {end:?} after {begin:?}"))
        .0
}

fn main() {
    println!("cargo:rerun-if-env-changed=HISTORY_SOURCE");
    let root = env::var_os("HISTORY_SOURCE")
        .map_or_else(|| PathBuf::from("../../../crates/files/src"), PathBuf::from);
    let read = |file: &str| {
        let path = root.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        fs::read_to_string(path).unwrap()
    };
    let save = |file: &str, content: String| {
        fs::write(
            PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(file),
            content,
        )
        .unwrap();
    };
    let intent = read("history/parametric/intent.rs");
    let model = read("history/parametric.rs");
    let formula = read("history/parametric/formula.rs");
    let rebuild = read("history/parametric/rebuild.rs");
    let feature = read("history/parametric/feature.rs");
    let output = read("history/parametric/output.rs");
    let origin = read("history/origin.rs");
    let ids = read("history/ids.rs");
    let tree = read("history.rs");

    let status = intent
        .split_once("/// Who answered a requirement\n")
        .unwrap()
        .1;
    let claim = between(
        &model,
        "pub fn with_claim(",
        "    /// The model with a note",
    );
    let after = between(
        &model,
        "let after = |name: &Key|",
        "        let status = own",
    );
    save(
        "edits.rs",
        format!(
            "{status}\nimpl ParametricModel {{ {claim} }}\nfn verdict(known: Known, name: Key, change: &str) -> Status {{ {after} after(&name) }}"
        ),
    );

    let outcomes = between(
        &origin,
        "/// Where the knowledge about something comes from",
        "/// A kind of knowledge",
    );
    let step = between(
        &feature,
        "/// Who came up with a step",
        "/// The first step of a body",
    );
    let first = between(&feature, "pub fn origin(", "    pub(crate) fn sketch");
    let say = between(&output, "fn say(", "    /// What is about");
    save(
        "losses.rs",
        format!("{outcomes}\n{step}\nimpl FirstFeature {{ {first} }} impl Told {{ {say} }}"),
    );

    let solve = &formula[formula.find("fn solve(").unwrap()..];
    let driven = between(&formula, "pub fn driven_by(", "\n}");
    let affected = between(&model, "pub fn affected_by(", "\n}");
    let steps = between(
        &feature,
        "pub(super) fn driven(",
        "    /// The names that faces",
    );
    save("steps.rs", format!("impl Part {{ {steps} }}"));
    let placed = between(&intent, "pub(super) fn placed(", "    /// Refuses a part");
    let displaced = between(&model, "fn displaced_by(", "    fn formulas_mut(");
    let geometry = between(&intent, "pub(super) fn geometry(", "\n}");
    save(
        "dependencies.rs",
        format!("{solve}\nimpl Parameters {{ {driven} }}"),
    );
    save(
        "assembly.rs",
        format!(
            "impl ParametricModel {{ {affected} }}\nimpl Parts {{ {displaced} }}\nimpl Check {{ {placed} {geometry} }}"
        ),
    );

    let sign = between(
        &formula,
        "/// How two numbers become one",
        "/// A size that follows",
    );
    let worked = between(
        &formula,
        "/// The value of a formula and how exact",
        "/// Why a formula",
    );
    let binary = between(
        &formula,
        "let (own, largest) = match sign",
        "\n            }\n        }",
    );
    let integer = between(
        &formula,
        "pub fn integer(",
        "    /// The same with another formula",
    );
    save("integer.rs", format!("impl Parameters {{ {integer} }}"));
    let limits = between(&rebuild, "const MEASURED:", "/// Why a model");
    let limit = between(&intent, "/// Which side of a limit", "impl Limit {");
    let judge = between(&rebuild, "fn slack_of(", "#[cfg(test)]");
    save(
        "math.rs",
        format!(
            "{sign}\n{worked}\n{limits}\n{limit}\n{judge}\nfn binary(a: Worked, sign: FormulaOp, b: Worked) -> Result<Worked, QuantityError> {{ let sign = &sign; let refused = |why| why; {binary} }}"
        ),
    );

    let numbered = between(
        &ids,
        "/// The ids of one kind",
        "    /// What the thing with an id",
    );
    let kinds = between(&ids, "macro_rules! ids", "/// What something is about");
    save("numbers.rs", format!("{kinds}\n{numbered}\n}}"));

    let bounds = between(&tree, "const MOST_DEEP:", "/// How a solid was made\n");
    let start = between(&tree, "let (mut depth, mut features)", "        for own");
    let fold = between(&tree, "depth = depth.max(", "\n        }");
    let within = between(&tree, "fn within(step:", "    /// A surface that nothing");
    save(
        "tree.rs",
        format!(
            "{bounds}\nfn initial() -> (usize,usize) {{ {start} (depth,features) }}\nfn add(mut depth:usize, mut features:usize, own: History) -> (usize,usize) {{ {fold} (depth,features) }}\nimpl History {{ {within} }}"
        ),
    );
}
