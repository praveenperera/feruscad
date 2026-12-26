//! Feasibility experiment: a parametric part written as a Fusion `.f3d` file without Fusion
//!
//! The recipe of a part is in [`recipe`], [`benchmark`] makes the part under test, [`lower`] turns
//! both its recipe and its solid into the records that the file format library writes, and
//! [`archive`] writes a file and reads it back

pub mod archive;
pub mod benchmark;
pub mod lower;
pub mod recipe;
