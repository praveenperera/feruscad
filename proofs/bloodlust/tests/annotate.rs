//! Contracts go onto the right functions, and onto nothing else

use std::fs;
use std::path::{Path, PathBuf};

use feruscad_bloodlust::annotate::{self, Anchor, AnnotateError};
use feruscad_bloodlust::expected::SHIPPED;
use feruscad_bloodlust::stage;

const ANCHOR: Anchor = Anchor {
    signature: "fn area(w: f64, h: f64) -> f64",
    attribute: "#[bloodlust::contract(effects())]",
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn added<'a>(before: &str, after: &'a str) -> Vec<&'a str> {
    let mut old = before.lines().peekable();
    let added = after
        .lines()
        .filter(|line| old.next_if_eq(line).is_none())
        .collect();
    assert_eq!(old.next(), None, "a line is gone or another one");
    added
}

#[test]
fn the_five_functions_that_ship_get_their_contracts() {
    let copy = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for shipped in &SHIPPED {
        let folder = Path::new("crates").join(shipped.folder);
        files.push(folder.join("Cargo.toml"));
        for target in shipped.targets {
            files.push(folder.join(target.file));
        }
    }
    files.sort();
    files.dedup();
    for file in &files {
        let to = copy.path().join(file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(root().join(file), to).unwrap();
    }

    stage::annotate(copy.path()).unwrap();

    let heap = "#[bloodlust::contract(effects(), no_alloc(static))]";
    let services = "#[bloodlust::contract(effects())]";
    let library =
        r#"bloodlust = { version = "=0.3.1", default-features = false, features = ["contract"] }"#;
    let expected: [(&str, &[&str]); 7] = [
        ("crates/check/Cargo.toml", &[library]),
        (
            "crates/check/src/motion_certificate/exact.rs",
            &[services, heap],
        ),
        ("crates/kernel/Cargo.toml", &[library]),
        ("crates/kernel/src/exact.rs", &[heap]),
        ("crates/units/Cargo.toml", &[library]),
        ("crates/units/src/text.rs", &[heap]),
        ("crates/units/src/unit.rs", &[heap]),
    ];
    assert_eq!(files.len(), expected.len());
    for (file, lines) in expected {
        let before = fs::read_to_string(root().join(file)).unwrap();
        let after = fs::read_to_string(copy.path().join(file)).unwrap();
        assert_eq!(added(&before, &after), lines, "{file}");
    }

    let kernel = fs::read_to_string(copy.path().join("crates/kernel/src/exact.rs")).unwrap();
    assert!(kernel.contains(&format!("#[inline]\n{heap}\nfn volume_near(")));
    assert!(kernel.contains("#[inline]\npub(crate) fn side_of_line("));
    let check = copy
        .path()
        .join("crates/check/src/motion_certificate/exact.rs");
    let check = fs::read_to_string(check).unwrap();
    assert!(check.contains(&format!("{services}\nfn orientation(")));
    assert!(check.contains(&format!("{heap}\npub(super) fn projected(")));
}

#[test]
fn only_a_function_at_the_top_of_the_file_counts() {
    let source = r#"// fn area(w: f64, h: f64) -> f64 {
const TEXT: &str = "fn area(w: f64, h: f64) -> f64 {";
mod inner {
    fn area(w: f64, h: f64) -> f64 { w }
}
struct S;
impl S {
    fn area(w: f64, h: f64) -> f64 { h }
}
/// Größe
#[inline]
pub(crate) fn area(
    w: f64,
    h: f64,
) -> f64 {
    w * h
}
"#;
    let expected = source.replace(
        "#[inline]\npub(crate)",
        "#[inline]\n#[bloodlust::contract(effects())]\npub(crate)",
    );
    assert_eq!(annotate::source(source, &[ANCHOR]).unwrap(), expected);
}

#[test]
fn a_function_that_is_gone_is_an_error() {
    let renamed = "fn surface(w: f64, h: f64) -> f64 { w * h }";
    let moved = "mod inner { fn area(w: f64, h: f64) -> f64 { w * h } }";
    for source in [renamed, moved, "// fn area(w: f64, h: f64) -> f64"] {
        assert!(matches!(
            annotate::source(source, &[ANCHOR]),
            Err(AnnotateError::Missing(name)) if name == "area"
        ));
    }
}

#[test]
fn two_functions_of_one_name_are_an_error() {
    let source = "#[cfg(unix)]\nfn area(w: f64, h: f64) -> f64 { w * h }\n\
                  #[cfg(not(unix))]\nfn area(w: f64, h: f64) -> f64 { h * w }\n";
    assert!(matches!(
        annotate::source(source, &[ANCHOR]),
        Err(AnnotateError::Repeated { name, count: 2 }) if name == "area"
    ));
}

#[test]
fn another_signature_is_an_error() {
    for found in [
        "fn area(w: f64, h: f64) -> Option<f64>",
        "fn area(w: f64, h: f32) -> f64",
        "fn area(h: f64, w: f64) -> f64",
        "fn area<T>(w: f64, h: f64) -> f64",
        "unsafe fn area(w: f64, h: f64) -> f64",
    ] {
        let source = format!("pub {found} {{ todo!() }}");
        match annotate::source(&source, &[ANCHOR]) {
            Err(AnnotateError::Changed { found: told, .. }) => assert_eq!(told, found),
            other => panic!("{found}: {other:?}"),
        }
    }
}

#[test]
fn a_second_contract_is_an_error() {
    for attribute in [
        "#[contract(effects())]",
        "#[bloodlust::contract(effects(fs))]",
    ] {
        let source = format!("{attribute}\nfn area(w: f64, h: f64) -> f64 {{ w * h }}");
        assert!(matches!(
            annotate::source(&source, &[ANCHOR]),
            Err(AnnotateError::Annotated(name)) if name == "area"
        ));
    }
}

#[test]
fn a_manifest_keeps_its_dependencies() {
    let manifest = r#"[package]
name = "part"

[dependencies]
# a comment
thiserror = "2"
zip = { version = "9", default-features = false, features = ["deflate"] }

[lints]
workspace = true
"#;
    let after = annotate::manifest(manifest, &["contract"]).unwrap();
    assert_eq!(
        added(manifest, &after),
        [
            r#"bloodlust = { version = "=0.3.1", default-features = false, features = ["contract"] }"#
        ]
    );
    assert!(matches!(
        annotate::manifest(&after, &["contract"]),
        Err(AnnotateError::AlreadyDepends)
    ));
    assert!(matches!(
        annotate::manifest("[package]\nname = \"part\"\n", &[]),
        Err(AnnotateError::NoDependencies)
    ));
}
