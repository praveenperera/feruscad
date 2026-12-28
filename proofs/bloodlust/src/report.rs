//! Reads the files of the checker
//!
//! A file becomes [`Root`]s only when it is a finished judgement of the right build. Fields that this program does not know, a verdict that
//! its own findings contradict, and a function that is listed twice are errors. So whoever has a [`Root`] need not look at the file again

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};

use serde::Deserialize;
use serde::de::IgnoredAny;
use thiserror::Error;

use crate::contract::{Allocation, Contract, Service};
use crate::expected::{Fault, Unit};
use crate::{HOST, RULES, RUST_COMMIT};

const INVENTORY_SCHEMA: u32 = 1;
const REPORT_SCHEMA: u32 = 3;

/// A diagnostic of the checker
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum Code {
    /// Uses a service that it does not name
    #[serde(rename = "BL101")]
    ForbiddenService,
    /// Can ask for memory
    #[serde(rename = "BL102")]
    PotentialAllocation,
    /// Can copy more often than allowed
    #[serde(rename = "BL104")]
    CopyLimit,
    /// Has a loop that does not pay
    #[serde(rename = "BL105")]
    UnmeteredCycle,
    /// Makes a budget of its own
    #[serde(rename = "BL106")]
    FreshBudget,
    /// A call that cannot be followed
    #[serde(rename = "BL201")]
    UnresolvedCall,
    /// Code that is not supported
    #[serde(rename = "BL202")]
    UnsupportedForm,
}

impl Display for Code {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ForbiddenService => "BL101",
            Self::PotentialAllocation => "BL102",
            Self::CopyLimit => "BL104",
            Self::UnmeteredCycle => "BL105",
            Self::FreshBudget => "BL106",
            Self::UnresolvedCall => "BL201",
            Self::UnsupportedForm => "BL202",
        })
    }
}

/// Why the checker could not follow something
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[expect(missing_docs, reason = "the names are those of the checker")]
pub enum UnknownReason {
    FunctionPointer,
    DynamicDispatch,
    RawFfi,
    OpaqueDependency,
    UnresolvedGeneric,
    HandedOver,
    UnmodeledIntrinsic,
    InlinedCallLoss,
    ExpansionCap,
    MissingDropGlue,
    InlineAssembly,
    UnsupportedShim,
    Coroutine,
    TaskSpawn,
    TlsInit,
    UnsupportedOperation,
    UnsupportedRoot,
}

impl UnknownReason {
    /// The diagnostic that goes with it
    pub const fn code(self) -> Code {
        match self {
            Self::FunctionPointer
            | Self::DynamicDispatch
            | Self::RawFfi
            | Self::OpaqueDependency
            | Self::UnresolvedGeneric
            | Self::HandedOver
            | Self::UnmodeledIntrinsic
            | Self::InlinedCallLoss
            | Self::ExpansionCap
            | Self::MissingDropGlue => Code::UnresolvedCall,
            Self::InlineAssembly
            | Self::UnsupportedShim
            | Self::Coroutine
            | Self::TaskSpawn
            | Self::TlsInit
            | Self::UnsupportedOperation
            | Self::UnsupportedRoot => Code::UnsupportedForm,
        }
    }
}

impl Display for UnknownReason {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FunctionPointer => "function-pointer",
            Self::DynamicDispatch => "dynamic-dispatch",
            Self::RawFfi => "raw-ffi",
            Self::OpaqueDependency => "opaque-dependency",
            Self::UnresolvedGeneric => "unresolved-generic",
            Self::HandedOver => "handed-over",
            Self::UnmodeledIntrinsic => "unmodeled-intrinsic",
            Self::InlinedCallLoss => "inlined-call-loss",
            Self::ExpansionCap => "expansion-cap",
            Self::MissingDropGlue => "missing-drop-glue",
            Self::InlineAssembly => "inline-assembly",
            Self::UnsupportedShim => "unsupported-shim",
            Self::Coroutine => "coroutine",
            Self::TaskSpawn => "task-spawn",
            Self::TlsInit => "tls-init",
            Self::UnsupportedOperation => "unsupported-operation",
            Self::UnsupportedRoot => "unsupported-root",
        })
    }
}

/// How often a function can ask for memory, on every path, also when it panics
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requests {
    /// Never more often than this
    AtMost(u64),
    /// The checker has no number
    Open,
}

/// What the checker found out about one function
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// The contract in the source
    pub contract: Contract,
    /// Services that it can use
    pub effects: BTreeSet<Service>,
    /// Whether it can ask for memory
    pub may_allocate: bool,
    /// What could not be followed, whether or not the contract depends on it
    pub unknowns: BTreeSet<UnknownReason>,
    /// How often it asks for memory
    pub requests: Requests,
    /// Calls that a generic function leaves to its caller, about which the verdict says nothing
    pub left_to_caller: usize,
    /// Why it does not pass. It passes if there is nothing here
    pub faults: BTreeSet<Fault>,
}

/// Why a file is no judgement
#[derive(Debug, Error)]
pub enum ReportError {
    /// The file has another shape
    #[error("the file cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    /// The file has another version
    #[error("the file has schema {found}, and this program reads {expected}")]
    Schema {
        /// The version that can be read
        expected: u32,
        /// The version of the file
        found: u32,
    },
    /// The checker did not get to a judgement
    #[error("the checker failed: {0}")]
    ToolFailure(String),
    /// The functions in the source are not those of the inventory
    #[error("the source and the inventory differ: {0}")]
    InventoryMismatch(String),
    /// The file is about another build
    #[error("the file is about {field} {found}, not {expected}")]
    OtherBuild {
        /// What differs
        field: &'static str,
        /// The value that was asked for
        expected: String,
        /// The value in the file
        found: String,
    },
    /// A function is listed twice
    #[error("`{0}` is listed twice")]
    Repeated(String),
    /// The parts of a judgement do not fit together
    #[error("the judgement of `{path}` contradicts itself: {what}")]
    Contradiction {
        /// The function
        path: String,
        /// What does not fit
        what: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    kind: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryFile {
    schema: u32,
    package: String,
    target: Library,
    features: Vec<String>,
    roots: Vec<InventoryRoot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryRoot {
    path: String,
    effects: BTreeSet<Service>,
    allocation: Allocation,
    #[serde(default)]
    copies: Option<u64>,
    #[serde(default)]
    steps: bool,
}

#[derive(Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
enum CheckFile {
    Complete {
        schema: u32,
        report: Box<Judgement>,
    },
    InventoryMismatch {
        #[serde(rename = "schema")]
        _schema: u32,
        mismatches: Vec<Mismatch>,
        #[serde(rename = "report")]
        _report: IgnoredAny,
    },
    ToolFailure {
        #[serde(rename = "schema")]
        _schema: u32,
        message: String,
        #[serde(default, rename = "diagnostics")]
        _diagnostics: Option<IgnoredAny>,
    },
}

#[derive(Deserialize)]
struct Mismatch {
    code: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Judgement {
    schema: u32,
    #[serde(rename = "run_id")]
    _run_id: String,
    package: String,
    target: Library,
    compiler_commit: String,
    host: String,
    features: Vec<String>,
    profile: String,
    rules_version: u32,
    roots: Vec<JudgedRoot>,
    #[serde(rename = "assumptions")]
    _assumptions: Vec<String>,
    #[serde(rename = "stats")]
    _stats: IgnoredAny,
    verdict: Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Verdict {
    Pass,
    Fail,
}

impl Verdict {
    const fn of(passes: bool) -> Self {
        if passes { Self::Pass } else { Self::Fail }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum CheckMode {
    None,
    StaticZeroAndRuntime,
    StaticZeroOnly,
    RuntimeOnly,
}

impl CheckMode {
    const fn of(allocation: &Allocation) -> Self {
        match allocation {
            Allocation::Unlimited {} => Self::None,
            Allocation::None {} => Self::StaticZeroAndRuntime,
            Allocation::NoneStaticOnly {} => Self::StaticZeroOnly,
            Allocation::Limited {
                allocations: Some(0),
                ..
            }
            | Allocation::Limited { bytes: Some(0), .. } => Self::StaticZeroAndRuntime,
            Allocation::Limited { .. } => Self::RuntimeOnly,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JudgedRoot {
    path: String,
    scope: Scope,
    declared: Contract,
    check_mode: CheckMode,
    inferred: Inferred,
    bounds: Bounds,
    findings: Vec<Finding>,
    // limits on copies and steps are only judged here, and never in `findings`
    #[serde(default)]
    bound_findings: BoundFindings,
    verdict: Verdict,
    #[serde(rename = "rule_hits")]
    _rule_hits: IgnoredAny,
    #[serde(rename = "exhaustion")]
    _exhaustion: IgnoredAny,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Scope {
    Concrete {},
    Generic { through_caller: Vec<IgnoredAny> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inferred {
    effects: BTreeSet<Service>,
    may_allocate: bool,
    unknowns: Vec<Unknown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unknown {
    reason: UnknownReason,
    #[serde(rename = "dimension")]
    _dimension: Dimension,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Dimension {
    Effects,
    Allocation,
    Both,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Bounds {
    Unchecked {},
    Checked {
        prefixes: Counts,
        // never returns if there is none
        #[serde(deserialize_with = "Option::deserialize")]
        returns: Option<Counts>,
        #[serde(rename = "operations")]
        _operations: IgnoredAny,
        #[serde(rename = "steps")]
        _steps: IgnoredAny,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Counts {
    allocations: Count,
    #[serde(rename = "copies")]
    _copies: Count,
    #[serde(rename = "relocations")]
    _relocations: Count,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Count {
    Finite {
        maximum: u64,
    },
    Repeated {
        #[serde(rename = "recursive")]
        _recursive: bool,
        #[serde(rename = "cycle")]
        _cycle: IgnoredAny,
    },
    Overflow {},
    Unknown {
        #[serde(rename = "reason")]
        _reason: UnknownReason,
        #[serde(rename = "at")]
        _at: IgnoredAny,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finding {
    code: Code,
    violation: Violation,
    #[serde(rename = "omitted")]
    _omitted: u64,
    #[serde(rename = "sources")]
    _sources: u64,
    #[serde(rename = "witnesses")]
    _witnesses: IgnoredAny,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Violation {
    ForbiddenService { service: Service },
    PotentialAllocation {},
    Unknown { unknown: Unknown },
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundFindings {
    copies: Option<Code>,
    steps: Option<Code>,
    creation: Option<Code>,
}

impl Count {
    const fn requests(&self) -> Requests {
        match self {
            Self::Finite { maximum } => Requests::AtMost(*maximum),
            Self::Repeated { .. } | Self::Overflow {} | Self::Unknown { .. } => Requests::Open,
        }
    }
}

impl Bounds {
    /// Paths that return are among all paths, so the larger number holds for both
    fn requests(&self) -> Requests {
        let Self::Checked {
            prefixes, returns, ..
        } = self
        else {
            return Requests::Open;
        };
        let all = prefixes.allocations.requests();
        let returning = returns
            .as_ref()
            .map_or(Requests::AtMost(0), |r| r.allocations.requests());
        match (all, returning) {
            (Requests::AtMost(a), Requests::AtMost(b)) => Requests::AtMost(a.max(b)),
            _ => Requests::Open,
        }
    }
}

impl Finding {
    fn fault(&self, inferred: &Inferred) -> Result<Fault, &'static str> {
        let (fault, code, is_backed) = match &self.violation {
            Violation::ForbiddenService { service } => (
                Fault::Service(*service),
                Code::ForbiddenService,
                inferred.effects.contains(service),
            ),
            Violation::PotentialAllocation {} => (
                Fault::Allocation,
                Code::PotentialAllocation,
                inferred.may_allocate,
            ),
            Violation::Unknown { unknown } => (
                Fault::Unknown(unknown.reason),
                unknown.reason.code(),
                inferred.unknowns.iter().any(|u| u.reason == unknown.reason),
            ),
        };
        if self.code != code {
            return Err("a finding has the code of another one");
        }
        if !is_backed {
            return Err("a finding has no fact behind it");
        }
        Ok(fault)
    }
}

impl JudgedRoot {
    fn faults(&self) -> Result<BTreeSet<Fault>, &'static str> {
        let mut faults = BTreeSet::new();
        for finding in &self.findings {
            faults.insert(finding.fault(&self.inferred)?);
        }
        let BoundFindings {
            copies,
            steps,
            creation,
        } = &self.bound_findings;
        faults.extend(copies.map(Fault::Copies));
        faults.extend(steps.map(Fault::Steps));
        faults.extend(creation.map(Fault::Creation));
        if self.verdict != Verdict::of(faults.is_empty()) {
            return Err("its verdict does not follow from its findings");
        }
        if self.check_mode != CheckMode::of(&self.declared.allocation) {
            return Err("its way of checking does not follow from its contract");
        }
        Ok(faults)
    }

    fn read(self) -> Result<(String, Root), ReportError> {
        let faults = match self.faults() {
            Ok(faults) => faults,
            Err(what) => {
                return Err(ReportError::Contradiction {
                    path: self.path,
                    what,
                });
            }
        };
        let root = Root {
            contract: self.declared,
            requests: self.bounds.requests(),
            effects: self.inferred.effects,
            may_allocate: self.inferred.may_allocate,
            unknowns: self.inferred.unknowns.iter().map(|u| u.reason).collect(),
            left_to_caller: match self.scope {
                Scope::Concrete {} => 0,
                Scope::Generic { through_caller } => through_caller.len(),
            },
            faults,
        };
        Ok((self.path, root))
    }
}

fn same<T: PartialEq + ToString>(
    field: &'static str,
    expected: T,
    found: T,
) -> Result<(), ReportError> {
    if expected == found {
        return Ok(());
    }
    Err(ReportError::OtherBuild {
        field,
        expected: expected.to_string(),
        found: found.to_string(),
    })
}

fn same_library(
    unit: &Unit,
    package: &str,
    target: &Library,
    features: &[String],
) -> Result<(), ReportError> {
    same("package", unit.package, package)?;
    same("target", "lib", target.kind.as_str())?;
    same("library", unit.library, target.name.as_str())?;
    same("features", String::new(), features.join(","))
}

fn same_schema(expected: u32, found: u32) -> Result<(), ReportError> {
    if expected == found {
        Ok(())
    } else {
        Err(ReportError::Schema { expected, found })
    }
}

fn unique<T>(
    roots: impl IntoIterator<Item = Result<(String, T), ReportError>>,
) -> Result<BTreeMap<String, T>, ReportError> {
    let mut all = BTreeMap::new();
    for root in roots {
        let (path, root) = root?;
        if all.contains_key(&path) {
            return Err(ReportError::Repeated(path));
        }
        all.insert(path, root);
    }
    Ok(all)
}

/// Reads the contracts that the checker found in the source of `unit`
pub fn inventory(text: &str, unit: &Unit) -> Result<BTreeMap<String, Contract>, ReportError> {
    let file: InventoryFile = serde_json::from_str(text)?;
    same_schema(INVENTORY_SCHEMA, file.schema)?;
    same_library(unit, &file.package, &file.target, &file.features)?;
    unique(file.roots.into_iter().map(|root| {
        let contract = Contract {
            effects: root.effects,
            allocation: root.allocation,
            copies: root.copies,
            steps: root.steps,
        };
        Ok((root.path, contract))
    }))
}

/// Reads the judgement about `unit`
pub fn judgement(text: &str, unit: &Unit) -> Result<BTreeMap<String, Root>, ReportError> {
    let report = match serde_json::from_str(text)? {
        CheckFile::Complete { schema, report } => {
            same_schema(REPORT_SCHEMA, schema)?;
            report
        }
        CheckFile::InventoryMismatch { mismatches, .. } => {
            let all: Vec<_> = mismatches
                .iter()
                .map(|Mismatch { code, path }| format!("{code} {path}"))
                .collect();
            return Err(ReportError::InventoryMismatch(all.join(", ")));
        }
        CheckFile::ToolFailure { message, .. } => return Err(ReportError::ToolFailure(message)),
    };
    same_schema(REPORT_SCHEMA, report.schema)?;
    same_library(unit, &report.package, &report.target, &report.features)?;
    same("compiler", RUST_COMMIT, report.compiler_commit.as_str())?;
    same("host", HOST, report.host.as_str())?;
    same("profile", "dev", report.profile.as_str())?;
    same("rules", RULES, report.rules_version)?;
    let verdict = report.verdict;
    let roots = unique(report.roots.into_iter().map(JudgedRoot::read))?;
    if verdict != Verdict::of(roots.values().all(|r| r.faults.is_empty())) {
        return Err(ReportError::Contradiction {
            path: unit.package.into(),
            what: "its verdict does not follow from those of its functions",
        });
    }
    Ok(roots)
}
