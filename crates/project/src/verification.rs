//! Answers to requirements, each for exactly the bytes that somebody looked at

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use feruscad_files::parametric::{Checker, Key, ParametricModel, Status};
use serde::{Deserialize, Serialize};

use crate::digest::Digest;
use crate::file_name::FileName;
use crate::json::Name;

/// The answer of a check
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// All of the requirements hold
    Holds,
    /// At least one of them does not
    Fails {
        /// What is wrong. None if nobody kept it
        reason: Option<String>,
    },
}

/// The files that somebody checked, and the digest over them
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeometryBinding {
    pub(crate) artifacts: BTreeSet<FileName>,
    pub(crate) digest: Digest,
}

impl GeometryBinding {
    /// Which files of the project were checked
    pub fn artifacts(&self) -> &BTreeSet<FileName> {
        &self.artifacts
    }

    /// The digest over their names, formats and bytes
    pub fn digest(&self) -> Digest {
        self.digest
    }
}

/// The bytes that a verdict is about. It says nothing about any others
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub(crate) source: Digest,
    pub(crate) model: Digest,
    pub(crate) geometry: Option<GeometryBinding>,
    pub(crate) check_inputs: Digest,
}

impl Binding {
    /// The digest over all source files with their names
    pub fn source(&self) -> Digest {
        self.source
    }

    /// The digest of the text of the model
    pub fn model(&self) -> Digest {
        self.model
    }

    /// The finished files that were checked. None if the check looked at the model alone
    pub fn geometry(&self) -> Option<&GeometryBinding> {
        self.geometry.as_ref()
    }

    /// The digest over the requirements, the settings of the check, and all notes about printers and
    /// materials
    pub fn check_inputs(&self) -> Digest {
        self.check_inputs
    }
}

/// Why a verdict is worth nothing any more, whatever the bytes are now
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Revocation {
    /// An edit invalidated the answer, even if the original bytes later return
    ModelChanged {
        /// The first change after the answer
        change: String,
    },
    /// Somebody changed the list of verdicts in an archive
    RecordAltered,
}

/// What holds a verdict to a design
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// It is about these bytes, and counts as long as they are those of the project
    Bound(Binding),
    /// It counts never again
    Revoked(Revocation),
}

/// A verdict with who gave it and what it is about
///
/// It is as good as the word of the checker. Whether it counts for the project of now is
/// [`Project::standing`](crate::Project::standing)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verification {
    pub(crate) requirements: BTreeSet<Key>,
    pub(crate) by: Checker,
    pub(crate) settings: String,
    pub(crate) verdict: Verdict,
    pub(crate) evidence: Evidence,
}

impl Verification {
    /// The requirements that were checked together
    pub fn requirements(&self) -> &BTreeSet<Key> {
        &self.requirements
    }

    /// Who gave the verdict
    pub fn by(&self) -> &Checker {
        &self.by
    }

    /// What the checker was told beside the design, such as a load
    pub fn settings(&self) -> &str {
        &self.settings
    }

    /// The answer. Without [`Standing::Current`] it is about another design
    pub fn verdict(&self) -> &Verdict {
        &self.verdict
    }

    /// What holds it to a design
    pub fn evidence(&self) -> &Evidence {
        &self.evidence
    }

    fn subject(&self) -> Subject {
        let by = match &self.by {
            Checker::Rebuild => None,
            Checker::Outside(name) => Some(name.clone()),
        };
        (self.requirements.clone(), by)
    }
}

/// A verdict from outside, about a project as it is now
#[derive(Clone, Debug)]
pub struct VerdictDraft {
    /// The requirements that were checked together
    pub requirements: BTreeSet<Key>,
    /// Who checked them, such as the name and version of a program
    pub by: String,
    /// What the checker was told beside the design, such as a load
    pub settings: String,
    /// The files of the project that were checked. Empty if the check looked at the model alone
    pub artifacts: BTreeSet<FileName>,
    /// The answer
    pub verdict: Verdict,
}

/// Why a verdict does not count for a project
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// The source files are others
    Source,
    /// The model is another one
    Model,
    /// A file that was checked is another one, or it is gone
    Geometry,
    /// The requirements, or the notes about printers and materials, are others
    CheckInputs,
    /// It counts never again
    Revoked(Revocation),
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source => f.write_str("the source is another one than the one that was checked"),
            Self::Model => f.write_str("the model is another one than the one that was checked"),
            Self::Geometry => f.write_str("a file that was checked is another one or gone"),
            Self::CheckInputs => {
                f.write_str("the requirements or the notes for the check are others")
            }
            Self::Revoked(Revocation::ModelChanged { change }) => {
                write!(f, "nobody checked it since the change {change}")
            }
            Self::Revoked(Revocation::RecordAltered) => {
                f.write_str("somebody changed the list of verdicts")
            }
        }
    }
}

/// Whether a verdict counts for a project as it is now
///
/// There is no way to set it. It is worked out from the digests each time
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Standing {
    /// Every byte that it is about is the same
    Current,
    /// It is about something else, for each of these reasons. There is at least one
    Invalidated(Vec<Cause>),
}

impl Standing {
    /// Whether the verdict counts
    pub fn is_current(&self) -> bool {
        matches!(self, Self::Current)
    }
}

/// Which verdict replaces which: a checker has one answer about the same requirements
type Subject = (BTreeSet<Key>, Option<String>);

/// All verdicts of a project, in one order that does not depend on when they came
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Verifications(BTreeMap<Subject, Verification>);

impl Verifications {
    /// Puts one in, and gives back the one that it replaces
    pub(crate) fn put(&mut self, own: Verification) -> Option<Verification> {
        self.0.insert(own.subject(), own)
    }

    /// Puts in what a rebuild measured, and nothing that comes from outside
    ///
    /// An answer that a change of the model took away is older than any that is here, and the digests
    /// of that one tell already whether it counts
    pub(crate) fn put_measured(&mut self, own: Verification) {
        match (&own.by, &own.evidence) {
            (Checker::Outside(_), _) => {}
            (Checker::Rebuild, Evidence::Bound(_)) => {
                self.put(own);
            }
            (Checker::Rebuild, Evidence::Revoked(_)) => {
                self.0.entry(own.subject()).or_insert(own);
            }
        }
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = &Verification> {
        self.0.values()
    }

    pub(crate) fn invalidate(&mut self, change: &str, affected: impl Fn(&Verification) -> bool) {
        for own in self.0.values_mut().filter(|v| affected(v)) {
            own.evidence = Evidence::Revoked(Revocation::ModelChanged {
                change: change.into(),
            });
        }
    }

    pub(crate) fn artifact_changed(&mut self, name: &FileName) {
        self.invalidate(&format!("{name} changed"), |own| {
            matches!(&own.evidence, Evidence::Bound(bound) if bound.geometry().is_some_and(|g|g.artifacts().contains(name)))
        });
    }

    /// Takes all of them away for good, as nobody can tell which one was changed
    pub(crate) fn revoked(mut self, why: &Revocation) -> Self {
        for own in self.0.values_mut() {
            own.evidence = Evidence::Revoked(why.clone());
        }
        self
    }
}

/// The answers that a model has, bound to what `binding` gives for a requirement
pub(crate) fn answers(
    model: &ParametricModel,
    binding: impl Fn(&BTreeSet<Key>) -> Binding,
) -> Vec<Verification> {
    let answer = |name: &Key, status: &Status| {
        let requirements = BTreeSet::from([name.clone()]);
        let bound = || Evidence::Bound(binding(&requirements));
        let (by, verdict, evidence) = match status {
            Status::Declared | Status::Unchecked => return None,
            Status::Measured => (Checker::Rebuild, Verdict::Holds, bound()),
            Status::Claimed { by } => (Checker::Outside(by.clone()), Verdict::Holds, bound()),
            Status::Failed { by, reason } => {
                let reason = Some(reason.clone());
                (by.clone(), Verdict::Fails { reason }, bound())
            }
            Status::Invalidated {
                held_before,
                by,
                by_change,
            } => {
                let verdict = if *held_before {
                    Verdict::Holds
                } else {
                    Verdict::Fails { reason: None }
                };
                let change = by_change.clone();
                let why = Revocation::ModelChanged { change };
                (by.clone(), verdict, Evidence::Revoked(why))
            }
        };
        Some(Verification {
            requirements,
            by,
            settings: String::new(),
            verdict,
            evidence,
        })
    };
    let all = model.requirements();
    all.filter_map(|(own, status)| answer(&own.name, status))
        .collect()
}

/// `verifications.json`
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerificationsText {
    verifications: Vec<VerificationText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationText {
    requirements: BTreeSet<Name>,
    by: CheckerText,
    settings: String,
    verdict: VerdictText,
    evidence: EvidenceText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CheckerText {
    Rebuild,
    Outside(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum VerdictText {
    Holds,
    Fails { reason: Option<String> },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum EvidenceText {
    Bound {
        source_digest: Digest,
        model_digest: Digest,
        geometry: Option<GeometryText>,
        check_inputs_digest: Digest,
    },
    Revoked(RevocationText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GeometryText {
    artifacts: BTreeSet<FileName>,
    digest: Digest,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RevocationText {
    ModelChanged { change: String },
    RecordAltered,
}

impl From<&Verifications> for VerificationsText {
    fn from(own: &Verifications) -> Self {
        Self {
            verifications: own.iter().map(VerificationText::from).collect(),
        }
    }
}

impl From<&Verification> for VerificationText {
    fn from(own: &Verification) -> Self {
        Self {
            requirements: own.requirements.iter().map(Name::from).collect(),
            by: match &own.by {
                Checker::Rebuild => CheckerText::Rebuild,
                Checker::Outside(name) => CheckerText::Outside(name.clone()),
            },
            settings: own.settings.clone(),
            verdict: match &own.verdict {
                Verdict::Holds => VerdictText::Holds,
                Verdict::Fails { reason } => VerdictText::Fails {
                    reason: reason.clone(),
                },
            },
            evidence: match &own.evidence {
                Evidence::Bound(own) => EvidenceText::Bound {
                    source_digest: own.source,
                    model_digest: own.model,
                    geometry: own.geometry.as_ref().map(|own| GeometryText {
                        artifacts: own.artifacts.clone(),
                        digest: own.digest,
                    }),
                    check_inputs_digest: own.check_inputs,
                },
                Evidence::Revoked(own) => EvidenceText::Revoked(match own {
                    Revocation::ModelChanged { change } => RevocationText::ModelChanged {
                        change: change.clone(),
                    },
                    Revocation::RecordAltered => RevocationText::RecordAltered,
                }),
            },
        }
    }
}

impl From<VerificationText> for Verification {
    fn from(own: VerificationText) -> Self {
        Self {
            requirements: own.requirements.into_iter().map(|own| own.0).collect(),
            by: match own.by {
                CheckerText::Rebuild => Checker::Rebuild,
                CheckerText::Outside(name) => Checker::Outside(name),
            },
            settings: own.settings,
            verdict: match own.verdict {
                VerdictText::Holds => Verdict::Holds,
                VerdictText::Fails { reason } => Verdict::Fails { reason },
            },
            evidence: match own.evidence {
                EvidenceText::Bound {
                    source_digest,
                    model_digest,
                    geometry,
                    check_inputs_digest,
                } => Evidence::Bound(Binding {
                    source: source_digest,
                    model: model_digest,
                    geometry: geometry.map(|own| GeometryBinding {
                        artifacts: own.artifacts,
                        digest: own.digest,
                    }),
                    check_inputs: check_inputs_digest,
                }),
                EvidenceText::Revoked(own) => Evidence::Revoked(match own {
                    RevocationText::ModelChanged { change } => Revocation::ModelChanged { change },
                    RevocationText::RecordAltered => Revocation::RecordAltered,
                }),
            },
        }
    }
}

impl VerificationsText {
    /// The verdicts, or what is wrong with the list
    pub(crate) fn verifications(self) -> Result<Verifications, String> {
        let mut all = Verifications::default();
        for own in self.verifications {
            let own = Verification::from(own);
            if own.requirements.is_empty() {
                return Err("a verdict is about no requirement".into());
            }
            let checked = match &own.evidence {
                Evidence::Bound(own) => own.geometry.as_ref(),
                Evidence::Revoked(_) => None,
            };
            if checked.is_some_and(|own| own.artifacts.is_empty()) {
                return Err("a verdict is about a list of files without a file".into());
            }
            if all.put(own).is_some() {
                return Err("one checker has two verdicts about the same requirements".into());
            }
        }
        Ok(all)
    }
}
