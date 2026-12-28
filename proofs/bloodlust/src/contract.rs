//! The words of a contract, as the checker writes them in its files

use std::collections::BTreeSet;
use std::fmt::{self, Display, Formatter};

use serde::Deserialize;

/// Something outside of the program that a function can use
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    /// Files
    Fs,
    /// The network
    Net,
    /// Standard input, output and error
    Stdio,
    /// The clock
    Clock,
    /// Variables of the environment
    Env,
    /// Other processes
    Process,
}

impl Display for Service {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fs => "fs",
            Self::Net => "net",
            Self::Stdio => "stdio",
            Self::Clock => "clock",
            Self::Env => "env",
            Self::Process => "process",
        })
    }
}

/// What a contract says about the heap
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Allocation {
    /// Nothing
    Unlimited {},
    /// `no_alloc`, which also needs a counting allocator at run time
    None {},
    /// `no_alloc(static)`, which only the checker enforces
    NoneStaticOnly {},
    /// `budget(...)`, which only a run-time guard enforces
    Limited {
        /// Most requests
        allocations: Option<u64>,
        /// Most bytes
        bytes: Option<u64>,
    },
}

/// Everything that a function promises
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    /// Services that it may use
    pub effects: BTreeSet<Service>,
    /// What it may ask of the heap
    pub allocation: Allocation,
    /// Most copies of a buffer
    #[serde(default)]
    pub copies: Option<u64>,
    /// Whether every loop has to pay for its steps
    #[serde(default)]
    pub steps: bool,
}

impl Contract {
    /// `effects()`, no service at all
    pub const fn no_services() -> Self {
        Self {
            effects: BTreeSet::new(),
            allocation: Allocation::Unlimited {},
            copies: None,
            steps: false,
        }
    }

    /// `effects(), no_alloc(static)`, neither a service nor the heap
    pub const fn no_heap() -> Self {
        Self {
            effects: BTreeSet::new(),
            allocation: Allocation::NoneStaticOnly {},
            copies: None,
            steps: false,
        }
    }

    /// Adds `budget(copies = n)`, or `no_copy` for zero
    pub const fn with_copies(mut self, most: u64) -> Self {
        self.copies = Some(most);
        self
    }

    /// Adds `steps`
    pub const fn with_steps(mut self) -> Self {
        self.steps = true;
        self
    }
}
