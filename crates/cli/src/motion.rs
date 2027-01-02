//! Results of the opt-in continuous motion check.

use std::fmt::Write as _;

use feruscad::MotionCertification;
use feruscad::motion_certificate::{Certificate, NotClear, Outcome, Track};
use feruscad_check::MAX_TEXT_BYTES;
use feruscad_kernel::Limit;
use feruscad_lang::json::Json;

pub struct Certifications(pub Result<Vec<MotionCertification>, Limit>);

impl Certifications {
    pub fn holds(&self) -> bool {
        self.why_open().is_none()
    }

    /// The line of the first requirement that is not certified
    pub fn why_open(&self) -> Option<String> {
        match &self.0 {
            Err(limit) => Some(format!("motion not_clear: {limit}")),
            Ok(results) => results
                .iter()
                .find(|result| !matches!(result.outcome, Outcome::Holds(_)))
                .map(result_line),
        }
    }

    pub fn text(&self, out: &mut String) {
        match &self.0 {
            Err(limit) => {
                let _ = writeln!(out, "motion not_clear: {limit}");
            }
            Ok(results) if results.is_empty() => {
                let _ = writeln!(out, "motion: no motion requirements");
            }
            Ok(results) => {
                for result in results {
                    let _ = writeln!(out, "{}", result_line(result));
                }
            }
        }
    }

    pub fn json(&self) -> Json {
        match &self.0 {
            Ok(results) => Json::List(results.iter().map(result_json).collect()),
            Err(limit) => Json::List(vec![Json::Object(vec![
                ("parts", Json::List(Vec::new())),
                ("gap_mm", Json::Null),
                ("status", "not_clear".into()),
                ("reason", limit.to_string().into()),
            ])]),
        }
    }
}

fn result_line(result: &MotionCertification) -> String {
    let (status, reason) = description(&result.outcome);
    format!("motion {status} for {}: {reason}", result.parts.join(", "))
}

fn description(outcome: &Outcome) -> (&'static str, String) {
    match outcome {
        Outcome::Holds(c) => {
            let count: usize = c.pairs.iter().map(|p| p.spans.len()).sum();
            (
                "certified",
                format!("{} pairs over {count} subintervals", c.pairs.len()),
            )
        }
        Outcome::Unsupported(why) => ("unsupported", why.to_string()),
        Outcome::NotClear(NotClear::Exhausted) => (
            "not_clear",
            "the search ended before it proved full coverage".into(),
        ),
        Outcome::NotClear(NotClear::Sample {
            parts: [a, b],
            at,
            gap,
        }) => {
            let measured = gap.map_or_else(
                || "the gap could not be measured".into(),
                |gap| format!("the measured gap is {gap} mm"),
            );
            (
                "not_clear",
                format!("{a} and {b} at drive value {at}: {measured}"),
            )
        }
    }
}

fn result_json(result: &MotionCertification) -> Json {
    let (status, reason) = description(&result.outcome);
    let mut fields = vec![
        (
            "parts",
            Json::List(result.parts.iter().map(|p| p.as_str().into()).collect()),
        ),
        (
            "gap_mm",
            result.gap.map_or(Json::Null, |g| Json::Number(g.in_mm())),
        ),
        ("status", status.into()),
        ("reason", reason.into()),
    ];
    if let Outcome::Holds(certificate) = &result.outcome {
        fields.push(("certificate", certificate_json(certificate)));
    }
    Json::Object(fields)
}

fn numbers(array: impl IntoIterator<Item = f64>) -> Json {
    Json::List(array.into_iter().map(Json::Number).collect())
}

fn track_json(track: Track) -> Json {
    let fields = match track {
        Track::Still {} => vec![("kind", "still".into())],
        Track::Slide { direction, ratio } => vec![
            ("kind", "slide".into()),
            ("direction", numbers(direction)),
            ("ratio", Json::Number(ratio)),
        ],
        Track::Turn {
            through,
            direction,
            ratio,
        } => vec![
            ("kind", "turn".into()),
            ("through", numbers(through)),
            ("direction", numbers(direction)),
            ("ratio", Json::Number(ratio)),
        ],
    };
    Json::Object(fields)
}

fn certificate_json(c: &Certificate) -> Json {
    let parts = c.claim.parts.iter().map(|p| {
        let mut fields = vec![
            ("name", p.name.as_str().into()),
            (
                "vertices",
                Json::List(p.vertices.iter().copied().map(numbers).collect()),
            ),
            ("track", track_json(p.track)),
        ];
        if let Some(partition) = &p.partition {
            let indices = |row: &[usize]| Json::List(row.iter().copied().map(Json::from).collect());
            fields.push((
                "partition",
                Json::Object(vec![
                    ("axis", partition.axis.into()),
                    (
                        "triangles",
                        Json::List(partition.triangles.iter().map(|t| indices(t)).collect()),
                    ),
                    (
                        "hulls",
                        Json::List(partition.hulls.iter().map(|h| indices(h)).collect()),
                    ),
                ]),
            ));
        }
        Json::Object(fields)
    });
    let pairs = c.pairs.iter().map(|pair| {
        let spans = pair.spans.iter().map(|s| {
            Json::Object(vec![
                ("range", numbers(s.range)),
                ("normal", numbers(s.normal)),
                ("separation", Json::Number(s.separation)),
                ("loss", Json::Number(s.loss)),
            ])
        });
        Json::Object(vec![
            (
                "parts",
                Json::List(pair.parts.into_iter().map(Json::from).collect()),
            ),
            ("radii", numbers(pair.radii)),
            ("spans", Json::List(spans.collect())),
        ])
    });
    let mut claim = vec![
        ("range", numbers(c.claim.range)),
        ("gap", Json::Number(c.claim.gap)),
        ("parts", Json::List(parts.collect())),
    ];
    if !c.claim.segments.is_empty() {
        claim.push((
            "segments",
            Json::List(
                c.claim
                    .segments
                    .iter()
                    .map(|s| {
                        Json::Object(vec![
                            ("range", numbers(s.range)),
                            (
                                "tracks",
                                Json::List(s.tracks.iter().copied().map(track_json).collect()),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ));
    }
    Json::Object(vec![
        ("claim", Json::Object(claim)),
        ("pairs", Json::List(pairs.collect())),
    ])
}

pub(crate) fn standalone(path: &std::path::Path) -> crate::Answer {
    use crate::{Answer, End};
    use feruscad::motion_certificate::{
        Options, Surface, certify, certify_contact, is_contact_json,
    };
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Rest {
        surfaces: [Surface; 2],
        target_gap: f64,
    }

    let failure = |end, status: &str, reason: String| Answer {
        end,
        text: format!("{}\n", serde_json::json!({"status":status,"reason":reason})),
    };
    let data = match crate::file::read(path) {
        Ok(data) => data,
        Err(e) => {
            return failure(
                End::Failed,
                "failed",
                format!("cannot read {}: {e}", path.display()),
            );
        }
    };
    let contact = match is_contact_json(&data) {
        Ok(contact) => contact,
        Err(e) => {
            return failure(
                End::Refused,
                "unsupported",
                format!("invalid request JSON: {e}"),
            );
        }
    };
    let text = if contact {
        let rest = match serde_json::from_slice::<Rest>(&data) {
            Ok(rest) => rest,
            Err(e) => {
                return failure(
                    End::Refused,
                    "unsupported",
                    format!("invalid contact request: {e}"),
                );
            }
        };
        match certify_contact(rest.surfaces, rest.target_gap) {
            Ok(c) => serde_json::to_string(&c),
            Err(_) => {
                return failure(
                    End::Refused,
                    "unsupported",
                    "no verified supporting plane and contact point pair".into(),
                );
            }
        }
    } else {
        let claim = match serde_json::from_slice(&data) {
            Ok(c) => c,
            Err(e) => {
                return failure(
                    End::Refused,
                    "unsupported",
                    format!("invalid clearance request: {e}"),
                );
            }
        };
        match certify(claim, Options::default()) {
            Outcome::Holds(c) => serde_json::to_string(&c),
            other => {
                let (status, why) = description(&other);
                return failure(End::Refused, status, why);
            }
        }
    };
    let mut text = text.expect("a verified finite certificate");
    text.push('\n');
    if text.len() > MAX_TEXT_BYTES {
        return failure(
            End::Refused,
            "unsupported",
            format!(
                "motion certificate exceeds the feruscad-check limit of {MAX_TEXT_BYTES} bytes"
            ),
        );
    }
    Answer {
        end: End::Done,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_limit_json_keeps_the_result_fields() {
        let result = Certifications(Err(Limit::Time)).json();
        assert_eq!(
            result,
            Json::List(vec![Json::Object(vec![
                ("parts", Json::List(Vec::new())),
                ("gap_mm", Json::Null),
                ("status", "not_clear".into()),
                ("reason", "the time of the budget is over".into()),
            ])])
        );
    }
}
