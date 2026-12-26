//! Writes SOLIDWORKS parts without SOLIDWORKS, to find out how far that goes
//!
//! Nothing here was opened in SOLIDWORKS. The tests compare the output with real files and read it back, which shows
//! that the layout is right as far as it is known, and no more

pub mod archive;
pub mod author;
pub mod container;
pub mod feature;
pub mod ir;
pub mod sketch;
