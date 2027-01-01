//! Compare each path and selection with the last reviewed report
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;
use std::sync::Mutex;
use std::{env, fs, slice, thread};

use feruscad_files::parametric::{IntentKind, Outcome};
use feruscad_lang::{json::Json, source::Source};

use super::{Fidelity, Omission, evaluate, key, lower, lower_part, measure, root};

// byte positions move with unrelated edits above the loss
type Loss<'a> = (Option<usize>, IntentKind, Outcome, &'a str);

impl Omission {
    fn identity(&self) -> Loss<'_> {
        (self.line, self.kind, self.outcome, &self.text)
    }
}

struct Model {
    path: String,
    whole: Fidelity,
    parts: BTreeMap<String, Fidelity>,
}

fn discover(dir: &Path, paths: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            discover(&path, paths);
        } else if path.extension().is_some_and(|ext| ext == "fcad") {
            paths.push(
                path.strip_prefix(root())
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/"),
            );
        }
    }
}

fn inspect(path: String) -> Model {
    let source = Source::new(&path, fs::read_to_string(root().join(&path)).unwrap());
    let design = evaluate(&source, &[]);
    let whole = measure(&source, design.parts(), lower(&source, key("model")));
    let mut parts = BTreeMap::new();
    let mut keys = BTreeSet::new();
    for part in design.parts() {
        let name = part.name().as_str();
        let id = key(name);
        assert!(
            keys.insert(id.clone()),
            "{path}: part key collision at {name}"
        );
        let capture = lower_part(&source, key("model"), id);
        parts.insert(
            name.to_owned(),
            measure(&source, slice::from_ref(part), capture),
        );
    }
    assert!(!parts.is_empty(), "{path}");
    Model { path, whole, parts }
}

impl Fidelity {
    fn status(&self) -> &'static str {
        match self {
            Self::CompleteEditableIr => "CompleteEditableIr",
            Self::PartialEditableIr(_) => "PartialEditableIr",
            Self::GenuineFixedOnly => "GenuineFixedOnly",
            Self::CaptureFailed(..) => "CaptureFailed",
        }
    }

    fn gaps(&self) -> &[Omission] {
        match self {
            Self::CompleteEditableIr | Self::GenuineFixedOnly => &[],
            Self::PartialEditableIr(notes) | Self::CaptureFailed(_, notes) => notes,
        }
    }

    fn counts(&self) -> BTreeMap<IntentKind, usize> {
        let mut counts = BTreeMap::new();
        for gap in self.gaps() {
            *counts.entry(gap.kind).or_default() += 1;
        }
        counts
    }

    pub(super) fn json(&self) -> Json {
        let error = match self {
            Self::CaptureFailed(error, _) => Json::from(error.to_string()),
            _ => Json::Null,
        };
        let gaps = self
            .gaps()
            .iter()
            .map(|gap| {
                Json::Object(vec![
                    ("kind", gap.kind.as_str().into()),
                    ("outcome", gap.outcome.as_str().into()),
                    ("line", gap.line.map_or(Json::Null, Into::into)),
                    (
                        "start_byte",
                        gap.span
                            .map_or(Json::Null, |span| (span.start as usize).into()),
                    ),
                    (
                        "end_byte",
                        gap.span
                            .map_or(Json::Null, |span| (span.end as usize).into()),
                    ),
                    ("source", gap.text.as_str().into()),
                ])
            })
            .collect();
        Json::Object(vec![
            ("status", self.status().into()),
            ("error", error),
            ("gaps", Json::List(gaps)),
        ])
    }

    fn row(&self, md: &mut String, path: &str, selection: &str, index: &BTreeMap<Loss<'_>, usize>) {
        let mut ids: Vec<_> = self
            .gaps()
            .iter()
            .map(|gap| index[&gap.identity()])
            .collect();
        ids.sort_unstable();
        let omissions = ids
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let error = match self {
            Self::CaptureFailed(error, _) => format!(" ({error:?})"),
            _ => String::new(),
        };
        writeln!(
            md,
            "| {path} | {selection} | {}{error} | {omissions} |",
            self.status()
        )
        .unwrap();
    }
}

#[derive(Default)]
struct Totals {
    complete: usize,
    partial: usize,
    fixed: usize,
    failed: usize,
    gaps: BTreeMap<IntentKind, usize>,
}

impl Totals {
    fn count<'a>(cases: impl Iterator<Item = &'a Fidelity>) -> Self {
        let mut totals = Self::default();
        for case in cases {
            match case {
                Fidelity::CompleteEditableIr => totals.complete += 1,
                Fidelity::PartialEditableIr(_) => totals.partial += 1,
                Fidelity::GenuineFixedOnly => totals.fixed += 1,
                Fidelity::CaptureFailed(..) => totals.failed += 1,
            }
            for kind in case.counts().into_keys() {
                *totals.gaps.entry(kind).or_default() += 1;
            }
        }
        totals
    }

    fn total(&self) -> usize {
        self.complete + self.partial + self.fixed + self.failed
    }

    fn json(&self) -> Json {
        Json::Object(vec![
            ("total", self.total().into()),
            ("complete", self.complete.into()),
            ("partial", self.partial.into()),
            ("fixed", self.fixed.into()),
            ("failed", self.failed.into()),
            (
                "gap_counts",
                Json::Object(
                    self.gaps
                        .iter()
                        .map(|(k, n)| (k.as_str(), (*n).into()))
                        .collect(),
                ),
            ),
        ])
    }

    fn row(&self, md: &mut String, scope: &str) {
        writeln!(
            md,
            "| {scope} | {} | {} | {} | {} | {} |",
            self.total(),
            self.complete,
            self.partial,
            self.fixed,
            self.failed
        )
        .unwrap();
    }
}

fn report(models: &[Model]) -> String {
    let whole = Totals::count(models.iter().map(|m| &m.whole));
    let parts = Totals::count(models.iter().flat_map(|m| m.parts.values()));
    let mut md = String::from(
        "# Shared IR baseline\n\n| Scope | Total | Complete | Partial | Fixed only | Failed |\n|---|---:|---:|---:|---:|---:|\n",
    );
    whole.row(&mut md, "Whole models");
    parts.row(&mut md, "Part selections");
    md.push_str("\n14 of 16 files under `examples/` are byte-identical to files under `models/`. The 94 paths and 191 selections cover 80 distinct file contents and 169 distinct content and part pairs.\n");
    md.push_str("\nEach case counts once per missing intent kind. Categories overlap.\n\n| Missing intent | Models | Selections |\n|---|---:|---:|\n");
    for kind in whole
        .gaps
        .keys()
        .chain(parts.gaps.keys())
        .collect::<BTreeSet<_>>()
    {
        writeln!(
            md,
            "| {} | {} | {} |",
            kind.as_str(),
            whole.gaps.get(kind).unwrap_or(&0),
            parts.gaps.get(kind).unwrap_or(&0)
        )
        .unwrap();
    }
    md.push_str("\nOmission numbers refer to the list for each file below. Repeated numbers retain multiplicity.\n\n| Model | Selection | Result | Reported omissions |\n|---|---|---|---|\n");
    let mut details = String::from("\n## Omissions by file\n");
    for model in models {
        let index: BTreeMap<_, _> = std::iter::once(&model.whole)
            .chain(model.parts.values())
            .flat_map(Fidelity::gaps)
            .map(Omission::identity)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .enumerate()
            .map(|(i, gap)| (gap, i + 1))
            .collect();
        model.whole.row(&mut md, &model.path, "(whole)", &index);
        for (name, result) in &model.parts {
            result.row(&mut md, &model.path, name, &index);
        }
        if !index.is_empty() {
            writeln!(details, "\n### `{}`\n\n```text", model.path).unwrap();
            for ((line, kind, outcome, excerpt), id) in index {
                let place = line.map_or("file".to_owned(), |line| format!("L{line}"));
                writeln!(
                    details,
                    "{id}  {place}  {}  {}  {}",
                    kind.as_str(),
                    outcome.as_str(),
                    Json::from(excerpt)
                )
                .unwrap();
            }
            details.push_str("```\n");
        }
    }
    md.push_str(&details);
    if let Some(path) = env::var_os("FERUSCAD_IR_REPORT_OUT") {
        let path = Path::new(&path);
        let rows = models
            .iter()
            .map(|model| {
                let selections = model
                    .parts
                    .iter()
                    .map(|(name, result)| {
                        Json::Object(vec![
                            ("part", name.as_str().into()),
                            ("result", result.json()),
                        ])
                    })
                    .collect();
                Json::Object(vec![
                    ("path", model.path.as_str().into()),
                    ("whole", model.whole.json()),
                    ("selections", Json::List(selections)),
                ])
            })
            .collect();
        let json = Json::Object(vec![
            ("model_counts", whole.json()),
            ("selection_counts", parts.json()),
            ("models", Json::List(rows)),
        ]);
        fs::write(path, format!("{json}\n")).unwrap();
        fs::write(path.with_extension("md"), &md).unwrap();
    }
    assert_eq!((whole.total(), parts.total()), (94, 191));
    md
}

/// The models of the repository
pub(super) fn paths() -> Vec<String> {
    let mut paths = vec![];
    for dir in [
        "examples",
        "models",
        "site/demos",
        "crates/project/tests/fixtures",
    ] {
        discover(&root().join(dir), &mut paths);
    }
    // the project plate is a separate passing control in the coverage matrix
    paths.retain(|path| path != "crates/project/tests/fixtures/plate.fcad");
    paths.sort();
    paths
}

#[test]
fn every_model_and_selection_matches_the_reviewed_baseline() {
    let queue = Mutex::new(paths().into_iter());
    let worker = || {
        std::iter::from_fn(|| queue.lock().unwrap().next())
            .map(inspect)
            .collect::<Vec<_>>()
    };
    let mut models = thread::scope(|scope| {
        let count = thread::available_parallelism().map_or(2, |all| all.get().clamp(2, 6));
        let workers: Vec<_> = (0..count).map(|_| scope.spawn(worker)).collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    models.sort_by(|a, b| a.path.cmp(&b.path));
    let content: Vec<_> = models
        .iter()
        .map(|m| fs::read(root().join(&m.path)).unwrap())
        .collect();
    let mut unique = BTreeSet::new();
    let mut selections = BTreeSet::new();
    let mut duplicates = 0;
    for (m, bytes) in models.iter().zip(&content) {
        unique.insert(bytes);
        selections.extend(m.parts.keys().map(|name| (bytes, name)));
        if m.path.starts_with("examples/")
            && models
                .iter()
                .zip(&content)
                .any(|(other, data)| other.path.starts_with("models/") && data == bytes)
        {
            duplicates += 1;
        }
    }
    assert_eq!((unique.len(), selections.len(), duplicates), (80, 169, 14));
    let actual = report(&models);
    let expected = include_str!("baseline.md");
    if actual != expected {
        let line = actual
            .lines()
            .zip(expected.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| actual.lines().count().min(expected.lines().count()));
        panic!(
            "IR coverage changed. Review the FERUSCAD_IR_REPORT_OUT diff and promote gains.\nexpected {:?}\nactual {:?}",
            expected.lines().nth(line),
            actual.lines().nth(line)
        );
    }
}
