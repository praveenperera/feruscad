//! Ordered fields shared by the command and file reports

use std::borrow::Cow;

use serde::{Serialize, Serializer};

use crate::fit::AskedFit;

/// A nested report value with field order and exact counts preserved
#[derive(Serialize)]
#[serde(untagged)]
pub enum ReportValue<'a> {
    /// An unavailable value in a required field
    Null,
    /// A truth value
    Bool(bool),
    /// A measurement in the unit of the field
    Number(f64),
    /// A whole count
    Count(usize),
    /// A name or description
    Text(Cow<'a, str>),
    /// Values in report order
    List(Vec<Self>),
    /// Named fields in report order
    #[serde(serialize_with = "object")]
    Object(Vec<(&'static str, Self)>),
}

fn object<S: Serializer>(
    fields: &[(&str, ReportValue<'_>)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(fields.iter().map(|(key, value)| (*key, value)))
}

impl<'a> ReportValue<'a> {
    pub(crate) fn text_or_null(text: Option<impl Into<Cow<'a, str>>>) -> Self {
        text.map_or(Self::Null, |s| Self::Text(s.into()))
    }
}

impl From<AskedFit> for ReportValue<'_> {
    fn from(own: AskedFit) -> Self {
        Self::Object(vec![
            ("relation", own.designed().as_str().into()),
            ("per_side_mm", Self::Number(own.gap().per_side_mm())),
            ("total_mm", Self::Number(own.gap().total_mm())),
        ])
    }
}

impl<'a> From<&'a str> for ReportValue<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text.into())
    }
}
