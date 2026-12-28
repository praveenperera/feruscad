//! Which functions are checked, and what has to come out

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};

use crate::annotate::Anchor;
use crate::contract::{Contract, Service};
use crate::report::{Code, UnknownReason};

/// Something that breaks a contract, or that keeps the checker from saying that it holds
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// It can use a service that it does not name
    Service(Service),
    /// It can ask for memory although it says that it never does
    Allocation,
    /// The checker cannot follow a call
    Unknown(UnknownReason),
    /// It can copy more often than it says
    Copies(Code),
    /// A loop can go on without paying
    Steps(Code),
    /// It makes a budget of its own
    Creation(Code),
}

impl Display for Fault {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Service(service) => write!(f, "{} {service}", Code::ForbiddenService),
            Self::Allocation => write!(f, "{} allocation", Code::PotentialAllocation),
            Self::Unknown(reason) => write!(f, "{} {reason}", reason.code()),
            Self::Copies(code) => write!(f, "{code} copies"),
            Self::Steps(code) => write!(f, "{code} steps"),
            Self::Creation(code) => write!(f, "{code} new budget"),
        }
    }
}

/// What the checker has to say about a function
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It passes, uses no service, leaves nothing open and never asks for memory
    NoHeap,
    /// It passes, uses no service and leaves nothing open. It may ask for memory
    NoServices,
    /// It fails for exactly these reasons
    Faults(BTreeSet<Fault>),
}

/// A function with its contract and its verdict
#[derive(Debug, Clone)]
pub struct Expected {
    /// The contract as the checker has to find it
    pub contract: Contract,
    /// The verdict
    pub outcome: Outcome,
}

/// One library and all functions in it that have a contract
#[derive(Debug, Clone)]
pub struct Unit {
    /// Short name for files and messages
    pub name: &'static str,
    /// Name of the package
    pub package: &'static str,
    /// Name of the library in it
    pub library: &'static str,
    /// The functions by their paths
    pub roots: BTreeMap<&'static str, Expected>,
}

/// A contract for a function that ships
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Neither a service nor the heap
    NoHeap,
    /// No service. The heap is allowed
    NoServices,
}

impl Policy {
    const fn attribute(self) -> &'static str {
        match self {
            Self::NoHeap => "#[bloodlust::contract(effects(), no_alloc(static))]",
            Self::NoServices => "#[bloodlust::contract(effects())]",
        }
    }

    fn expected(self) -> Expected {
        match self {
            Self::NoHeap => Expected {
                contract: Contract::no_heap(),
                outcome: Outcome::NoHeap,
            },
            Self::NoServices => Expected {
                contract: Contract::no_services(),
                outcome: Outcome::NoServices,
            },
        }
    }
}

/// A function that ships
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// File in the crate
    pub file: &'static str,
    /// Path as the checker writes it
    pub path: &'static str,
    /// Signature that the contract was written for
    pub signature: &'static str,
    /// The contract
    pub policy: Policy,
}

impl Target {
    /// Where the contract goes
    pub const fn anchor(&self) -> Anchor {
        Anchor {
            signature: self.signature,
            attribute: self.policy.attribute(),
        }
    }
}

/// A crate that ships, with the functions to check in it
#[derive(Debug, Clone, Copy)]
pub struct Crate {
    /// Folder in `crates`
    pub folder: &'static str,
    /// Name of the package
    pub package: &'static str,
    /// Name of the library in it
    pub library: &'static str,
    /// Its functions
    pub targets: &'static [Target],
}

impl Crate {
    /// What the checker has to say about it
    pub fn unit(&self) -> Unit {
        Unit {
            name: self.folder,
            package: self.package,
            library: self.library,
            roots: self
                .targets
                .iter()
                .map(|t| (t.path, t.policy.expected()))
                .collect(),
        }
    }
}

/// Every function that ships and is checked
///
/// `side_of_line` in the kernel is left out on purpose. Its exact fallback has to allocate, see the README
pub const SHIPPED: [Crate; 3] = [
    Crate {
        folder: "units",
        package: "feruscad-units",
        library: "feruscad_units",
        targets: &[
            Target {
                file: "src/unit.rs",
                path: "crate::unit::scaled",
                signature: "fn scaled(count: f64, up: u64, down: u64) -> f64",
                policy: Policy::NoHeap,
            },
            Target {
                file: "src/text.rs",
                path: "crate::text::scan_number",
                signature: "fn scan_number(text: &str) -> Option<Scanned<'_>>",
                policy: Policy::NoHeap,
            },
        ],
    },
    Crate {
        folder: "kernel",
        package: "feruscad-kernel",
        library: "feruscad_kernel",
        targets: &[Target {
            file: "src/exact.rs",
            path: "crate::exact::volume_near",
            signature: "fn volume_near(a: V3, b: V3, c: V3, d: V3) -> (f64, f64)",
            policy: Policy::NoHeap,
        }],
    },
    Crate {
        folder: "check",
        package: "feruscad-check",
        library: "feruscad_check",
        targets: &[
            Target {
                file: "src/motion_certificate/exact.rs",
                path: "crate::motion_certificate::exact::projected",
                signature: "fn projected(facet: [[f64; 3]; 3], axis: usize) -> Triangle",
                policy: Policy::NoHeap,
            },
            Target {
                file: "src/motion_certificate/exact.rs",
                path: "crate::motion_certificate::exact::orientation",
                signature: "fn orientation(a: Point, b: Point, c: Point) -> Ordering",
                policy: Policy::NoServices,
            },
        ],
    },
];

/// The package with the controls, whose folder in `crates` only exists in the copy
pub const CONTROLS: &str = "feruscad-bloodlust-controls";

/// What the checker has to say about `controls/src/lib.rs`
pub fn controls() -> Unit {
    use Fault::{Allocation, Copies, Service as Uses, Steps, Unknown};

    let broken = |contract, fault| Expected {
        contract,
        outcome: Outcome::Faults(BTreeSet::from([fault])),
    };
    let clean = |contract| Expected {
        contract,
        outcome: Outcome::NoHeap,
    };
    let (services, heap) = (Contract::no_services, Contract::no_heap);
    Unit {
        name: "controls",
        package: CONTROLS,
        library: "feruscad_bloodlust_controls",
        roots: BTreeMap::from([
            ("crate::clock", broken(services(), Uses(Service::Clock))),
            ("crate::delayed", broken(services(), Uses(Service::Clock))),
            ("crate::stdout", broken(services(), Uses(Service::Stdio))),
            ("crate::dropped", broken(services(), Uses(Service::Stdio))),
            ("crate::boxed", broken(heap(), Allocation)),
            ("crate::grown", broken(heap(), Allocation)),
            ("crate::reserved", broken(heap(), Allocation)),
            (
                "crate::copied_twice",
                broken(services().with_copies(1), Copies(Code::CopyLimit)),
            ),
            (
                "crate::unchecked_loop",
                broken(services().with_steps(), Steps(Code::UnmeteredCycle)),
            ),
            (
                "crate::pointer",
                broken(heap(), Unknown(UnknownReason::FunctionPointer)),
            ),
            (
                "crate::dynamic",
                broken(heap(), Unknown(UnknownReason::DynamicDispatch)),
            ),
            ("crate::length", clean(heap())),
            ("crate::digits", clean(heap())),
            ("crate::identity<T>", clean(heap().with_copies(0))),
            ("crate::{impl#1 Length}::mm", clean(heap().with_copies(0))),
            ("crate::copied_once", clean(heap().with_copies(1))),
            ("crate::checked_loop", clean(heap().with_steps())),
        ]),
    }
}
