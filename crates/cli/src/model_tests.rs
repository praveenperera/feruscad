//! Run and report the examples in a model

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use feruscad_lang::diagnostic::{Code, Diagnostic};
use feruscad_lang::json::Json;
use feruscad_lang::source::Source;
use feruscad_lang::{FileName, Limits, TestFinding, TestJob, TestResult, TestStatus, run_tests};

use crate::args::TestArgs;
use crate::file::read;
use crate::model::read_model;
use crate::printer::{Chosen, For};
use crate::show::{failure, line};
use crate::{Answer, End};

pub fn test(args: &TestArgs) -> Answer {
    let source = match read_model(&args.file, args.json) {
        Ok(source) => source,
        Err(answer) => return answer,
    };
    let folder = args.file.parent().unwrap_or_else(|| Path::new("."));
    let printer = match Chosen::new(
        args.printer.as_deref(),
        None,
        &For::Model(folder),
        args.json,
    ) {
        Ok(printer) => printer,
        Err(answer) => return answer,
    };
    let read_input = |name: FileName<'_>| match name {
        FileName::OfModel(path) | FileName::OfCaller(path) => read(&folder.join(path)),
    };
    let results = match ModelTests::run(
        &TestJob {
            source: &source,
            filter: args.filter.as_deref(),
            printer: printer.printer.clone(),
            limits: Limits {
                time: Duration::from_secs(args.seconds),
                ..Limits::default()
            },
            read: &read_input,
        },
        args.json,
    ) {
        Ok(results) => results,
        Err(answer) => return answer,
    };
    if results.0.is_empty() {
        let (message, hint) = if args.filter.is_some() {
            (
                "no test names match the filter",
                "use another filter or leave it out",
            )
        } else {
            (
                "the model declares no tests",
                "add a `test \"name\" { holds }` block",
            )
        };
        return failure(Code::BadCommand, message, hint, args.json);
    }
    let end = if results.is_good() {
        End::Done
    } else {
        End::Refused
    };
    let text = if args.json {
        let mut fields = vec![
            ("ok", Json::Bool(results.is_good())),
            ("file", source.name().into()),
            ("printer", printer.json()),
        ];
        fields.extend(results.fields(&source));
        line(fields)
    } else {
        format!("{}\n{}", printer.text(), results.text(&source))
    };
    Answer { text, end }
}

fn bad_source(source: &Source, problems: &[Diagnostic], json: bool) -> Answer {
    let text = if json {
        line(vec![
            ("ok", Json::Bool(false)),
            ("file", source.name().into()),
            (
                "problems",
                Json::List(
                    problems
                        .iter()
                        .map(|problem| problem.to_json(source))
                        .collect(),
                ),
            ),
        ])
    } else {
        problems
            .iter()
            .map(|problem| problem.render(source) + "\n")
            .collect()
    };
    Answer {
        text,
        end: End::Failed,
    }
}

/// All selected cases, in declaration order
#[derive(Default)]
pub struct ModelTests(Vec<TestResult>);

impl ModelTests {
    pub fn run(job: &TestJob<'_>, json: bool) -> Result<Self, Answer> {
        run_tests(job)
            .map(Self)
            .map_err(|problems| bad_source(job.source, &problems, json))
    }

    pub fn is_good(&self) -> bool {
        self.0.iter().all(|case| case.status == TestStatus::Pass)
    }

    fn count(&self, status: TestStatus) -> usize {
        self.0
            .iter()
            .filter(|result| result.status == status)
            .count()
    }

    pub fn fields(&self, source: &Source) -> [(&'static str, Json); 2] {
        [
            (
                "counts",
                Json::Object(vec![
                    ("pass", self.count(TestStatus::Pass).into()),
                    ("fail", self.count(TestStatus::Fail).into()),
                    ("not_clear", self.count(TestStatus::NotClear).into()),
                ]),
            ),
            (
                "tests",
                Json::List(
                    self.0
                        .iter()
                        .map(|result| result_json(source, result))
                        .collect(),
                ),
            ),
        ]
    }

    pub fn text(&self, source: &Source) -> String {
        if self.0.is_empty() {
            return "no model tests declared\n".into();
        }
        let mut text = String::new();
        for case in &self.0 {
            let _ = writeln!(text, "{} {}", case.status.as_str(), case.name);
            if case.status != TestStatus::Pass {
                let _ = writeln!(text, "  expected {}", case.expected);
            }
            for finding in &case.findings {
                let place = source.place(finding.span.start);
                let _ = writeln!(
                    text,
                    "  {} at {}:{}  {}",
                    finding.code,
                    source.name(),
                    place.line,
                    finding.message
                );
            }
        }
        let _ = writeln!(
            text,
            "{} passed, {} failed, {} not clear",
            self.count(TestStatus::Pass),
            self.count(TestStatus::Fail),
            self.count(TestStatus::NotClear)
        );
        text
    }
}

fn result_json(source: &Source, result: &TestResult) -> Json {
    Json::Object(vec![
        ("name", result.name.clone().into()),
        ("description", result.description.clone().into()),
        ("line", source.place(result.span.start).line.into()),
        ("expected", result.expected.clone().into()),
        ("status", result.status.as_str().into()),
        (
            "findings",
            Json::List(
                result
                    .findings
                    .iter()
                    .map(|finding| finding_json(source, finding))
                    .collect(),
            ),
        ),
    ])
}

fn finding_json(source: &Source, finding: &TestFinding) -> Json {
    let place = source.place(finding.span.start);
    Json::Object(vec![
        ("status", finding.status.as_str().into()),
        ("code", finding.code.clone().into()),
        ("message", finding.message.clone().into()),
        ("line", place.line.into()),
        ("column", place.column.into()),
    ])
}
