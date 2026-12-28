//! Checks contracts on functions that ship, in a copy of the workspace
//!
//! [`annotate`] finds the functions by their signatures and puts the contracts on them, [`stage`] does that in a copy, [`tool`] runs Cargo
//! and the checker there, [`report`] reads what the checker wrote, and [`verdict`] compares it with what [`expected`] says

pub mod annotate;
pub mod contract;
pub mod expected;
pub mod lock;
pub mod report;
pub mod stage;
pub mod tool;
pub mod verdict;

/// Release of the checker and of the library with the attribute, which have to be the same
pub const VERSION: &str = "0.3.1";

/// Commit of that release
pub const COMMIT: &str = "c2ef8684f0d7ea26d3fe9c59cf192d12888612e2";

/// Release of Rust that the checker is made for
pub const RUST: &str = "1.101.0";

/// Commit of that compiler
pub const RUST_COMMIT: &str = "4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25";

/// The only system that the checker runs on
pub const HOST: &str = "x86_64-unknown-linux-gnu";

/// Version of the checker's rules
pub const RULES: u32 = 7;
