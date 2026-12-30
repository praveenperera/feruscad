//! The parts of a Fusion `.f3d` file as an editable graph, without any format library
//!
//! A [`package::Package`] holds the members of the archive, a [`segment::Segment`] the records of
//! one of its streams, and a [`kernel::Stream`] the solids. Each can be read, changed and written
//! again. A package and a segment write back the same bytes when nothing changed, and a stream
//! writes its records in the form that Fusion opens

pub mod assembly;
pub mod assets;
pub mod bytes;
pub mod design;
pub mod forms;
pub mod held;
pub mod item;
pub mod kernel;
pub mod measure;
pub mod names;
pub mod package;
pub mod parameter;
pub mod plain;
pub mod plane;
pub mod segment;
pub mod solid;
pub mod spline;
pub mod tables;
