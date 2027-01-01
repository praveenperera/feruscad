//! Archives that are made to do harm, or that are none

use std::collections::BTreeSet;
use std::io::{Cursor, Write};

use feruscad_project::{
    ArchiveError, FileName, Limits, OpenError, open_project_bytes, open_project_bytes_within,
    save_project_bytes, save_project_bytes_within,
};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::bracket::whole;
use crate::zipped::{Files, relist, swap, unzipped, zipped};

fn saved() -> Vec<u8> {
    save_project_bytes(&whole()).unwrap().bytes
}

#[track_caller]
fn refused(bytes: &[u8], limits: &Limits) -> ArchiveError {
    match open_project_bytes_within(bytes, limits) {
        Err(OpenError::Archive(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// The saved archive with one more entry, whatever its name
fn with_entry(name: &str, contents: &[u8]) -> Vec<u8> {
    let mut files = unzipped(&saved());
    files.insert(name.into(), contents.to_vec());
    zipped(&files)
}

#[test]
fn names_that_leave_the_folder_or_break_on_some_system_are_refused() {
    let long = "a".repeat(300);
    for name in [
        "../evil.fcad",
        "source/../../evil.fcad",
        "source/./a.fcad",
        "/etc/passwd",
        "source//a.fcad",
        "source\\..\\a.fcad",
        "C:/a.fcad",
        "source/nul.fcad",
        "source/COM1",
        "source/a.",
        "source/a\nb",
        &long,
    ] {
        let why = refused(&with_entry(name, b"x"), &Limits::STANDARD);
        assert!(matches!(why, ArchiveError::Name(_)), "{name}: {why}");
        assert!(name.parse::<FileName>().is_err(), "{name}");
    }
    let name = "deckel/größe 2.fcad";
    assert_eq!(name.parse::<FileName>().unwrap().as_str(), name);
}

#[test]
fn two_entries_with_one_name_are_refused() {
    let bytes = saved();
    // a second entry whose name gets the same length, so that only its letters have to change
    let own = with_entry("source/main.fcaX", b"other");
    let text = b"source/main.fcaX";
    let mut twice = own.clone();
    for at in 0..=own.len() - text.len() {
        if own[at..].starts_with(text) {
            twice[at + text.len() - 1] = b'd';
        }
    }
    let why = refused(&twice, &Limits::STANDARD);
    assert!(matches!(why, ArchiveError::Twice { .. }), "{why}");
    // and so are two that are one on a system without capital letters
    let why = refused(&with_entry("source/Main.fcad", b"x"), &Limits::STANDARD);
    assert!(matches!(why, ArchiveError::Twice { .. }), "{why}");
    assert!(open_project_bytes(&bytes).is_ok());
}

#[test]
fn an_archive_that_swells_is_refused_before_it_is_unpacked() {
    // 20 MiB of zeros take 20 kB
    let bomb = with_entry("artifacts/zeros.stl", &vec![0; 20 << 20]);
    assert!(bomb.len() < 1 << 20);
    let why = refused(&bomb, &Limits::STANDARD);
    let name = "artifacts/zeros.stl".to_owned();
    assert_eq!(why, ArchiveError::Swells { name, most: 200 });
    // many small ones together are no better
    let mut files = unzipped(&saved());
    for row in 0..60 {
        files.insert(format!("artifacts/{row}.stl"), vec![0; 1 << 20]);
    }
    let packed = zipped(&files);
    let most = (60 << 20) / packed.len() as u64 - 1;
    let limits = Limits {
        growth: most,
        ..Limits::STANDARD
    };
    let name = "the archive".to_owned();
    let why = refused(&packed, &limits);
    assert_eq!(why, ArchiveError::Swells { name, most });
}

#[test]
fn an_entry_that_lies_about_its_length_is_refused() {
    let mut files = Files::new();
    files.insert("manifest.json".into(), vec![b' '; 5000]);
    let mut bytes = zipped(&files);
    let mark = 5000_u32.to_le_bytes();
    let places: Vec<usize> = (0..bytes.len() - 4)
        .filter(|&at| bytes[at..].starts_with(&mark))
        .collect();
    assert!(!places.is_empty());
    for at in places {
        bytes[at..at + 4].copy_from_slice(&10_u32.to_le_bytes());
    }
    let why = refused(&bytes, &Limits::STANDARD);
    assert!(matches!(why, ArchiveError::Damaged(_)), "{why}");
}

#[test]
fn every_limit_holds_for_opening_and_for_saving() {
    let bytes = saved();
    let standard = Limits::STANDARD;
    let largest = unzipped(&bytes).values().map(Vec::len).max().unwrap() as u64;
    let limits = [
        Limits {
            archive_bytes: bytes.len() as u64 - 1,
            ..standard
        },
        Limits {
            unpacked_bytes: largest,
            ..standard
        },
        Limits {
            entry_bytes: largest - 1,
            ..standard
        },
        Limits {
            json_bytes: 1000,
            ..standard
        },
        Limits {
            entries: 9,
            ..standard
        },
    ];
    let project = whole();
    for limits in limits {
        let read = refused(&bytes, &limits).to_string();
        let written = save_project_bytes_within(&project, &limits).unwrap_err();
        assert_eq!(written.to_string(), read);
    }
}

#[test]
fn a_link_is_no_file() {
    let options = SimpleFileOptions::default();
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .add_symlink("source/main.fcad", "/etc/passwd", options)
        .unwrap();
    let bytes = archive.finish().unwrap().into_inner();
    let why = refused(&bytes, &Limits::STANDARD);
    assert!(matches!(why, ArchiveError::NoPlainFile { .. }), "{why}");
}

#[test]
fn no_cut_and_no_flipped_byte_gives_the_saved_project_with_other_bytes() {
    let bytes = saved();
    for length in [0, 1, 100, bytes.len() / 2, bytes.len() - 1] {
        let why = refused(&bytes[..length], &Limits::STANDARD);
        assert!(matches!(why, ArchiveError::Damaged(_)), "{length}: {why}");
    }
    let whole = unzipped(&bytes);
    // stored entries have their bytes in the archive as they are
    for (name, own) in &whole {
        let places = bytes.windows(own.len());
        let start = places
            .enumerate()
            .find(|(_, found)| *found == own.as_slice())
            .unwrap_or_else(|| panic!("{name}"))
            .0;
        let mut flipped = bytes.clone();
        flipped[start + own.len() / 2] ^= 1;
        match open_project_bytes(&flipped) {
            Err(OpenError::Archive(ArchiveError::Damaged(_))) => {
                assert!(!name.starts_with("artifacts/"), "{name}");
            }
            // a finished file can be made again, so the design opens without it
            Ok(own) => {
                assert!(name.starts_with("artifacts/"), "{name}");
                assert!(!own.report.is_clean());
                assert_eq!(own.project.artifacts().len(), 1);
            }
            Err(other) => panic!("{name}: {other}"),
        }
    }
}

#[test]
fn other_archives_and_other_versions_say_what_they_are() {
    let mut files = Files::new();
    files.insert("3D/3dmodel.model".into(), b"<model/>".to_vec());
    let own = open_project_bytes(&zipped(&files));
    assert!(matches!(own, Err(OpenError::NoProject)));

    let mut files = unzipped(&saved());
    swap(
        &mut files,
        "manifest.json",
        "\"version\": 1",
        "\"version\": 2, \"new\": 0",
    );
    let own = open_project_bytes(&zipped(&files));
    assert!(matches!(own, Err(OpenError::Version { found: 2 })));

    let mut files = unzipped(&saved());
    swap(
        &mut files,
        "manifest.json",
        "\"version\": 1",
        "\"version\": 1, \"new\": 0",
    );
    let why = open_project_bytes(&zipped(&files)).unwrap_err().to_string();
    assert!(why.contains("unknown field `new`"), "{why}");
}

#[test]
fn a_file_in_the_wrong_folder_or_a_number_beyond_all_is_refused() {
    let mut files = unzipped(&saved());
    swap(
        &mut files,
        "manifest.json",
        "\"path\": \"model.json\"",
        "\"path\": \"source/main.fcad\"",
    );
    let why = open_project_bytes(&zipped(&files)).unwrap_err().to_string();
    assert!(why.contains("source/main.fcad is no place"), "{why}");

    let mut files = unzipped(&saved());
    swap(
        &mut files,
        "model.json",
        "\"amount\": 60.0",
        "\"amount\": 1e999",
    );
    let own = open_project_bytes(&zipped(&files));
    assert!(matches!(own, Err(OpenError::Model(_))), "{own:?}");
}

#[test]
fn a_very_long_row_of_parameters_is_refused_before_anybody_follows_it() {
    let mut files = unzipped(&saved());
    let mut model: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let parameters = model["parameters"].as_array_mut().unwrap();
    let count = 100_000;
    for row in 0..count {
        let formula = if row + 1 == count {
            serde_json::json!([{"value": {"amount": 1.0}}])
        } else {
            serde_json::json!([{"parameter": format!("p{}", row + 1)}])
        };
        let name = format!("p{row}");
        parameters.push(serde_json::json!({"name": name, "formula": formula}));
    }
    let text = serde_json::to_vec(&model).unwrap();
    files.insert("model.json".into(), text);
    let mut own = Cursor::new(Vec::new());
    let mut archive = ZipWriter::new(&mut own);
    // stored, as this much of the same would count as an archive that swells
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, contents) in &files {
        archive.start_file(name.as_str(), options).unwrap();
        archive.write_all(contents).unwrap();
    }
    archive.finish().unwrap();
    let why = open_project_bytes(&own.into_inner()).unwrap_err();
    assert!(why.to_string().contains("in a row"), "{why}");
}

#[test]
fn metadata_file_and_folder_clash_is_refused_on_open() {
    let mut files = unzipped(&saved());
    let mut manifest: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    let members = manifest["members"].as_array_mut().unwrap();
    for path in ["metadata/a", "metadata/a/b"] {
        let bytes = b"note".to_vec();
        let digest = feruscad_project::Digest::of(&bytes).to_string();
        files.insert(path.into(), bytes);
        members.push(serde_json::json!({
            "path": path,
            "role": {"metadata": "note"},
            "bytes": 4,
            "sha256": digest,
        }));
    }
    files.insert(
        "manifest.json".into(),
        serde_json::to_vec(&manifest).unwrap(),
    );
    let err = open_project_bytes(&zipped(&files)).unwrap_err();
    assert!(
        matches!(
            err,
            OpenError::Project(feruscad_project::ProjectError::Clash(_, _))
        ),
        "{err:?}"
    );
}

#[test]
fn many_face_names_on_a_portable_mesh_open_in_linear_time() {
    use feruscad_files::parametric::{
        FirstFeature, FirstWork, ModelParts, ParametricModel, PlannedPart,
    };
    use feruscad_kernel::{BoxPosition, FaceName, ORIGIN, block, v3};
    use feruscad_project::{Project, ProjectParts, with_portable_solids};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Instant;

    let cube = block(v3(10.0, 10.0, 10.0), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .to_mesh()
        .to_solid()
        .unwrap();
    let tris: Vec<_> = cube.triangles().collect();
    let owned: Vec<FaceName> = (0..8_000)
        .map(|i| FaceName::feature(&format!("n{i:05}")))
        .collect();
    let refs: Vec<(&FaceName, &[_])> = owned.iter().map(|n| (n, tris.as_slice())).collect();
    let named = cube.with_named_parts(&refs).unwrap();

    let model = ParametricModel::new(
        crate::bracket::key("many"),
        ModelParts {
            parts: vec![PlannedPart::single(
                crate::bracket::key("p"),
                FirstFeature {
                    name: crate::bracket::key("stock"),
                    work: FirstWork::Imported(Arc::new(named)),
                },
                vec![],
            )],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let (model, lost) = with_portable_solids(&model).unwrap();
    assert!(lost.is_empty());
    let project = Project::new(ProjectParts {
        sources: crate::bracket::sources(crate::bracket::SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    let saved = save_project_bytes(&project).unwrap();
    let start = Instant::now();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert!(back.report.is_clean());
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "opening 8,000 face names took {elapsed:?}"
    );
    let FirstWork::Imported(reopened) = &back.project.model().parts()[0]
        .single_body()
        .unwrap()
        .first
        .work
    else {
        panic!("expected imported solid");
    };
    assert_eq!(reopened.face_names().len(), 8_000);
}

#[test]
fn nested_tools_stop_at_the_project_limit_on_save_and_open() {
    use crate::bracket::{SOURCE, bracket, key, sources};
    use crate::zipped::relist;
    use feruscad_files::parametric::{
        Boolean, Operand, PlannedBody, PlannedFeature, StepOrigin, Work,
    };
    use feruscad_project::{ModelReadError, NotPortable, Project, ProjectError, ProjectParts};

    let nested = |levels| {
        let original = bracket();
        let stock = &original.parts()[0].single_body().unwrap().first;
        let mut steps = vec![];
        for i in 0..levels {
            let mut first = stock.clone();
            first.name = key(&format!("stock_{i}"));
            let name = key(&format!("tool_{i}"));
            let body = PlannedBody {
                name: name.clone(),
                first,
                then: steps,
            };
            steps = vec![PlannedFeature {
                name,
                origin: StepOrigin::Authored,
                work: Work::Boolean {
                    op: Boolean::Common,
                    tool: Operand::Construction(Box::new(body)),
                },
            }];
        }
        let model = original
            .with_feature(&key("plate"), steps.pop().unwrap())
            .unwrap();
        Project::new(ProjectParts {
            sources: sources(SOURCE),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
    };
    assert!(matches!(
        nested(9),
        Err(ProjectError::NotPortable(NotPortable::ToolNesting))
    ));
    let project = nested(8).unwrap();
    let bytes = save_project_bytes(&project).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert_eq!(opened.project.model().parts(), project.model().parts());

    let files = unzipped(&bytes);
    // go beyond serde's generic nesting limit as well as the project limit
    for more in [1, 32] {
        let mut model: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
        let last = model["parts"][0]["then"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap();
        let root = &mut last["work"]["common"]["construction"];
        let mut link = root.clone();
        link["then"][0]["work"]["common"]["construction"] = serde_json::Value::Null;
        for i in 0..more {
            let mut parent = link.clone();
            parent["first"]["name"] = format!("extra_{i}").into();
            parent["then"][0]["name"] = format!("extra_tool_{i}").into();
            parent["then"][0]["work"]["common"]["construction"] = root.take();
            *root = parent;
        }
        let mut altered = files.clone();
        altered.insert("model.json".into(), serde_json::to_vec(&model).unwrap());
        relist(&mut altered, "model.json");
        let error = open_project_bytes(&zipped(&altered)).unwrap_err();
        assert!(
            matches!(error, OpenError::Model(ModelReadError::ToolNesting)),
            "{error}"
        );
    }
}

/// The places of all objects in a text, such as `/parts/0/first`
fn objects(own: &Value, at: &str, all: &mut Vec<String>) {
    match own {
        Value::Object(fields) => {
            all.push(at.into());
            for (name, own) in fields {
                objects(own, &format!("{at}/{name}"), all);
            }
        }
        Value::Array(rows) => {
            for (row, own) in rows.iter().enumerate() {
                objects(own, &format!("{at}/{row}"), all);
            }
        }
        _ => {}
    }
}

#[test]
fn an_object_with_a_field_of_a_later_program_is_refused_wherever_it_is() {
    let files = unzipped(&saved());
    for name in [
        "manifest.json",
        "model.json",
        "ledger.json",
        "verifications.json",
    ] {
        let mut text: Value = serde_json::from_slice(&files[name]).unwrap();
        if name == "model.json" {
            let hole = &mut text["parts"][0]["then"][0]["work"]["pocket"];
            let offset = json!([{ "value": { "amount": 0.0, "length": 1 } }]);
            hole["on"] = json!({ "face_offset": { "face": hole["on"]["face"], "offset": offset } });
        }
        let open = |text: &Value| {
            let mut files = files.clone();
            files.insert(name.into(), serde_json::to_vec(text).unwrap());
            if name != "manifest.json" {
                relist(&mut files, name);
            }
            open_project_bytes(&zipped(&files))
        };
        assert!(open(&text).is_ok());
        let mut all = Vec::new();
        objects(&text, "", &mut all);
        assert!(all.len() > 3, "{name}");
        for at in all {
            let mut later = text.clone();
            let fields = later.pointer_mut(&at).and_then(Value::as_object_mut);
            fields
                .unwrap()
                .insert("of_a_later_program".into(), json!(1));
            let why = open(&later).expect_err(&format!("{name}{at}")).to_string();
            if at.is_empty() {
                let file = if name == "model.json" {
                    "the model of the project"
                } else {
                    name
                };
                assert!(why.contains("unknown field `of_a_later_program`"), "{why}");
                assert!(why.contains(file), "{why}");
            }
        }
    }
}

#[test]
fn a_model_with_the_fields_of_the_first_program_opens() {
    let mut files = unzipped(&saved());
    let mut text: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let fields = text.as_object_mut().unwrap();
    fields.remove("ids").unwrap();
    let names: Vec<_> = fields.keys().map(String::as_str).collect();
    let first = [
        "mates",
        "name",
        "occurrences",
        "outputs",
        "parameters",
        "parts",
        "requirements",
    ];
    assert_eq!(BTreeSet::from_iter(names), BTreeSet::from(first));
    files.insert("model.json".into(), serde_json::to_vec(&text).unwrap());
    relist(&mut files, "model.json");
    let back = open_project_bytes(&zipped(&files)).unwrap();
    assert!(back.report.altered.is_empty());
    assert_eq!(back.project.model().parts(), whole().model().parts());
}
