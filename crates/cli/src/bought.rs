//! Whether the STEP files behind a design were read as a whole

use std::path::{Path, PathBuf};

use feruscad::{Budget, Fault, LostBody, StepFile, StepReference};
use feruscad_lang::Limits;
use feruscad_lang::json::Json;

use crate::file::read;

/// What came out of a STEP file, and what is missing
pub struct Source {
    bodies: usize,
    lost: Vec<LostBody>,
    references: Vec<StepReference>,
}

impl Source {
    pub fn of(file: &StepFile) -> Self {
        Self {
            bodies: file.bodies().len(),
            lost: file.lost(),
            references: file.references().to_vec(),
        }
    }

    pub fn fields(&self) -> Vec<(&'static str, Json)> {
        let lost = self.lost.iter().map(|own| {
            Json::Object(vec![
                ("name", own.name.clone().into()),
                ("places", own.places.into()),
                ("reason", own.fault.to_string().into()),
            ])
        });
        let references = self.references.iter().map(|own| {
            Json::Object(vec![
                ("name", own.name.clone().into()),
                ("kind", own.kind.to_string().into()),
                ("count", own.count.into()),
                ("places", own.places.into()),
            ])
        });
        vec![
            ("bodies", self.bodies.into()),
            ("is_whole", Json::Bool(self.lost.is_empty())),
            ("unread", Json::List(lost.collect())),
            ("beside", Json::List(references.collect())),
        ]
    }
}

/// A STEP file that a design was made from
pub struct Bought {
    path: PathBuf,
    source: Source,
}

impl Bought {
    /// The STEP files among the inputs of a design
    ///
    /// A model may take the bodies that it needs from a file and leave one that nobody can read. The
    /// files for other programs then lack it, and only the source can say so
    pub fn among(inputs: &[PathBuf]) -> Result<Vec<Self>, Fault> {
        let is_step = |path: &&PathBuf| {
            let ending = path.extension().and_then(|own| own.to_str());
            ending.is_some_and(|own| {
                own.eq_ignore_ascii_case("step") || own.eq_ignore_ascii_case("stp")
            })
        };
        let steps = inputs.iter().filter(is_step);
        // one that went away or is damaged after the model read it tells nothing any more
        let limits = Limits::default();
        let budget = Budget::new().time(limits.time).triangles(limits.triangles);
        let found = steps.filter_map(|path| Some((path, read(path).ok()?)));
        found
            .map(|(path, bytes)| {
                let file = budget.run(|| StepFile::read(&bytes))?;
                Ok(Self {
                    path: path.clone(),
                    source: Source::of(&file),
                })
            })
            .collect()
    }

    pub fn json(&self) -> Json {
        let mut fields = vec![("file", self.path().display().to_string().into())];
        fields.extend(self.source.fields());
        Json::Object(fields)
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// The warning for a file with a body that nobody could read
    pub fn warning(&self) -> Option<String> {
        let Source { bodies, lost, .. } = &self.source;
        let named: Vec<String> = lost
            .iter()
            .take(5)
            .map(|own| format!("{:?}, because {}", own.name, own.fault))
            .collect();
        let more = match lost.len().saturating_sub(5) {
            0 => String::new(),
            more => format!("; and {more} more"),
        };
        (!lost.is_empty()).then(|| {
            format!(
                "warning: {}: {} of its {bodies} bodies could not be read, so no file from it is whole: {}{more}",
                self.path().display(),
                lost.len(),
                named.join("; ")
            )
        })
    }
}
