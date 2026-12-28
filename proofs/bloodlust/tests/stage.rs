//! The copy is complete, has the same dependencies, and goes away

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use feruscad_bloodlust::lock::{self, Lock, LockError};
use feruscad_bloodlust::stage::Stage;
use feruscad_bloodlust::tool::{Checker, Settings, Tools};

const BEFORE: &str = r#"version = 4

[[package]]
name = "part"
version = "0.2.0"
dependencies = [
 "thiserror",
]

[[package]]
name = "thiserror"
version = "2.0.18"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aa"
"#;

fn locked(text: &str) -> Lock {
    Lock::read(text).unwrap()
}

/// The lock file as Cargo leaves it after the attribute came to `part`
fn after() -> String {
    lock::with_pins(BEFORE).unwrap().replacen(
        "dependencies = [\n \"thiserror\"",
        "dependencies = [\n \"bloodlust\",\n \"thiserror\"",
        1,
    )
}

#[test]
fn the_attribute_only_adds_pinned_packages() {
    let after = after();
    locked(&after)
        .only_adds_to(&locked(BEFORE), &["part"])
        .unwrap();
    // the new edge is only right where a contract was put in
    assert!(matches!(
        locked(&after).only_adds_to(&locked(BEFORE), &[]),
        Err(LockError::Changed(name)) if name == "part 0.2.0"
    ));
}

#[test]
fn a_changed_dependency_is_an_error() {
    for (from, to, name) in [
        ("2.0.18", "2.0.24", "thiserror 2.0.18"),
        ("\"aa\"", "\"bb\"", "thiserror 2.0.18"),
        (" \"thiserror\",\n", "", "part 0.2.0"),
    ] {
        let other = after().replacen(from, to, 1);
        match locked(&other).only_adds_to(&locked(BEFORE), &["part"]) {
            Err(LockError::Changed(found)) => assert_eq!(found, name),
            found => panic!("{from}: {found:?}"),
        }
    }
}

#[test]
fn a_package_without_a_pin_is_an_error() {
    let other = after().replace("name = \"winnow\"\nversion = \"1.0.5\"", {
        "name = \"winnow\"\nversion = \"1.0.6\""
    });
    assert!(matches!(
        locked(&other).only_adds_to(&locked(BEFORE), &["part"]),
        Err(LockError::Unpinned(name)) if name == "winnow 1.0.6"
    ));
}

#[test]
fn the_lock_file_of_the_workspace_takes_the_pins() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let before = fs::read_to_string(path).unwrap();
    let after = lock::with_pins(&before).unwrap();
    assert!(after.contains("name = \"bloodlust\"\nversion = \"0.3.1\"\n"));
    locked(&after).only_adds_to(&locked(&before), &[]).unwrap();
    assert_eq!(lock::with_pins(&after).unwrap(), after);
}

fn repository() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let git = |arguments: &[&str]| {
        let done = Command::new("git")
            .current_dir(home.path())
            .args(arguments)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    let write = |name: &str, text: &str| fs::write(home.path().join(name), text).unwrap();
    git(&["init", "--quiet"]);
    fs::create_dir(home.path().join("src")).unwrap();
    write(".gitignore", "target\n");
    write("src/lib.rs", "committed");
    write("gone.rs", "");
    symlink("src/lib.rs", home.path().join("link.rs")).unwrap();
    git(&["add", "."]);
    write("src/lib.rs", "changed");
    write("new.rs", "new");
    write("target", "built");
    fs::remove_file(home.path().join("gone.rs")).unwrap();
    home
}

#[test]
fn the_copy_has_the_working_tree_and_goes_away() {
    let home = repository();
    let stage = Stage::copy_of(home.path()).unwrap();
    let copy = stage.workspace();
    let read = |name: &str| fs::read_to_string(copy.join(name)).unwrap();
    assert_eq!(read("src/lib.rs"), "changed");
    assert_eq!(read("new.rs"), "new");
    assert_eq!(
        fs::read_link(copy.join("link.rs")).unwrap(),
        PathBuf::from("src/lib.rs")
    );
    for absent in ["gone.rs", "target", ".git"] {
        assert!(!copy.join(absent).exists(), "{absent}");
    }

    let folder = copy.parent().unwrap().to_owned();
    assert!(folder.exists());
    stage.remove().unwrap();
    assert!(!folder.exists());

    let stage = Stage::copy_of(home.path()).unwrap();
    let folder = stage.folder("");
    // as when a run ends with an error
    drop(stage);
    assert!(!folder.exists());
}

#[test]
fn only_the_pinned_version_of_the_checker_is_taken() {
    let home = repository();
    let stage = Stage::copy_of(home.path()).unwrap();
    let settings = Settings {
        wrap: vec!["env".into()],
        jobs: 1,
        timeout: 1,
        out: None,
    };
    let tools = Tools::new(&stage, &settings);
    let command = home.path().join("cargo-bloodlust");
    for (version, is_taken) in [
        ("0.3.1 (1.101.0)", true),
        ("0.3.0 (1.101.0)", false),
        ("0.3.2 (1.101.0)", false),
        ("0.3.1 (1.102.0)", false),
    ] {
        let script = format!("#!/bin/sh\necho 'bloodlust-checker {version}'\n");
        fs::write(&command, script).unwrap();
        fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
        let found = tools.checker(&Checker::Installed(command.clone()));
        assert_eq!(found.is_ok(), is_taken, "{version}");
    }
    let nowhere = Checker::Installed(home.path().join("nothing"));
    assert!(tools.checker(&nowhere).is_err());
}
