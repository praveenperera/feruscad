//! The application protocol that a STEP file follows

use std::fmt::{self, Display, Formatter};

/// The application protocol whose words a written STEP file uses
///
/// Both describe the same solids, names, colors and assemblies with the same numbers.
/// [`read_step`](crate::read_step) takes either one
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StepSchema {
    /// ISO 10303-214, `AUTOMOTIVE_DESIGN`. Old programs read it too
    #[default]
    Ap214,
    /// ISO 10303-242 of 2014, `AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`, the successor of
    /// AP203 and AP214
    ///
    /// Later editions only add to the first one, and nothing here needs that. So the file names the
    /// first, which the most programs know
    Ap242,
}

impl StepSchema {
    /// The name in the header, with the object identifier of the edition
    pub(super) fn identifier(self) -> &'static str {
        match self {
            Self::Ap214 => "AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }",
            Self::Ap242 => {
                "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }"
            }
        }
    }

    /// What the `APPLICATION_CONTEXT` calls the field of work
    pub(super) fn application(self) -> &'static str {
        match self {
            Self::Ap214 => "core data for automotive mechanical design processes",
            Self::Ap242 => "managed model based 3d engineering",
        }
    }

    /// The name and the year in the `APPLICATION_PROTOCOL_DEFINITION`
    ///
    /// The formal schemas ask for `automotive_design_lf` and for `_mim_lf` at the end of the other
    /// one. CAD programs leave both endings out, and so do these
    pub(super) fn protocol(self) -> (&'static str, u16) {
        match self {
            Self::Ap214 => ("automotive_design", 2000),
            Self::Ap242 => ("ap242_managed_model_based_3d_engineering", 2014),
        }
    }

    /// The categories of a product that is made of others
    pub(super) fn assembly_categories(self) -> &'static [&'static str] {
        match self {
            // `assembly` is not among the categories that AP214 lists
            Self::Ap214 => &["part"],
            Self::Ap242 => &["part", "assembly"],
        }
    }
}

impl Display for StepSchema {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ap214 => "AP214",
            Self::Ap242 => "AP242",
        })
    }
}
