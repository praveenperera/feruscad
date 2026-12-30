//! The words of the archive for lists of choices in other crates
//!
//! Each list is written out again here, so a new choice there stops the build instead of getting
//! into a file under a name that nobody decided about

use feruscad_files::StepSchema;
use feruscad_files::parametric::{
    Boolean, CardinalAxis, IntentKind, Limit, Measurement, Origin, Outcome, PlannedCornerJoin,
    PlannedUndercut, ProfileBoolOp, Purpose, StepOrigin,
};
use feruscad_kernel::{GearHand, GivesWay, PlaneName, ToothPlane};
use serde::{Deserialize, Serialize};

macro_rules! words {
    ($($(#[$doc:meta])* $own:ident for $other:ident { $($word:ident),* $(,)? })*) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
            #[serde(rename_all = "snake_case")]
            pub(crate) enum $own { $($word),* }

            impl From<$other> for $own {
                fn from(own: $other) -> Self {
                    match own { $($other::$word => Self::$word),* }
                }
            }

            impl From<$own> for $other {
                fn from(own: $own) -> Self {
                    match own { $($own::$word => Self::$word),* }
                }
            }
        )*
    };
}

words! {
    BooleanWord for Boolean { Join, Cut, Common }
    /// Where the knowledge about something comes from
    OriginWord for Origin { Authored, Imported, Inferred, Generated }
    /// Who came up with a step
    StepOriginWord for StepOrigin { Authored, Inferred, Generated }
    /// What became of something
    OutcomeWord for Outcome {
        Preserved, Translated, Approximated, Fixed, Unsupported, Missing, Invalidated,
    }
    /// A kind of knowledge
    IntentWord for IntentKind {
        Geometry, Places, Features, Sketches, Equations, Choices, Mates, Requirements, Verdicts,
    }
    /// What a requirement is about
    PurposeWord for Purpose { Functional, Manufacturing }
    /// Which side of a limit is allowed
    LimitWord for Limit { AtLeast, AtMost, Greater, Less, Equal, NotEqual, GreaterOrEqual, LessOrEqual }
    /// The measured property of a finished part
    MeasurementWord for Measurement { SizeX, SizeY, SizeZ, Volume }
    ProfileBoolWord for ProfileBoolOp { Union, Difference, Intersection }
    CornerJoinWord for PlannedCornerJoin { Round, Bevel, Miter }
    /// A plane through the origin
    PlaneWord for PlaneName { Xy, Yz, Zx, Xz, Yx, Zy }
    /// A signed world axis
    AxisWord for CardinalAxis { PosX, NegX, PosY, NegY, PosZ, NegZ }
    /// The way in which leaning teeth wind
    HandWord for GearHand { Right, Left }
    /// Where the module of leaning teeth is measured
    ToothPlaneWord for ToothPlane { Normal, Transverse }
    /// What changes where the ring of a train would touch the feet of the planets
    GivesWayWord for GivesWay { RingTips, InnerFeet }
    /// Whether the feet of teeth may lose a part of their flanks
    UndercutWord for PlannedUndercut { Refused, Allowed }
    /// The words of a STEP file
    SchemaWord for StepSchema { Ap214, Ap242 }
}
