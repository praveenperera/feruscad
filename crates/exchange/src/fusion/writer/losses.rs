//! Which losses that other writers have do not happen here
//!
//! The list of losses says for every target what a fixed boundary would no longer follow. This writer
//! keeps some of these forms as sketches

use std::collections::BTreeSet;

use feruscad_files::parametric::Key;

use crate::Transfer;

/// Whether a complete history here keeps a form
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// A sketch or a step holds it, alone, turned around an axis, repeated on a circle or swept
    Kept,
    /// No history here has a form for it
    Lost,
}

/// The forms by the code that the shared list of losses has for them. This is the only place that
/// reads such a code
macro_rules! forms {
    ($($fate:ident { $($form:ident = $code:literal,)* })*) => {
        /// A form that a fixed boundary does not follow
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Form { $($($form,)*)* }

        impl Form {
            #[cfg(test)]
            const ALL: &[(Self, &str)] = &[$($((Self::$form, $code),)*)*];

            fn read(code: &str) -> Option<Self> {
                match code {
                    $($($code => Some(Self::$form),)*)*
                    _ => None,
                }
            }

            fn fate(self) -> Fate {
                match self {
                    $($(Self::$form => Fate::$fate,)*)*
                }
            }
        }
    };
}

forms! {
    Kept {
        ComputedProfile2d = "computed_profile_2d",
        ProfileLoop = "profile_loop",
        Path = "path",
        Slot = "slot",
        RegularPolygon = "regular_polygon",
        Shape = "shape",
        ShapeOperand = "shape_operand",
        Cone = "cone",
        Sphere = "sphere",
        Revolve = "revolve",
        Pattern = "pattern",
        RingPattern = "ring_pattern",
        Mechanical = "mechanical",
        MechanicalOperand = "mechanical_operand",
        ExternalGear = "external_gear",
        InternalGear = "internal_gear",
        PlanetarySun = "planetary_sun",
        PlanetaryPlanet = "planetary_planet",
        PlanetaryRing = "planetary_ring",
        PressureAngle = "pressure_angle",
        Backlash = "backlash",
        RootClearance = "root_clearance",
        TipCut = "tip_cut",
        Undercut = "undercut",
        ProfileShift = "profile_shift",
        GivesWay = "gives_way",
        ThreadedRod = "threaded_rod",
        ThreadCutter = "thread_cutter",
    }
    Lost {
        Ellipse = "ellipse",
        ProfileBoolean = "profile_boolean",
        ProfileOffset = "profile_offset",
        Spring = "spring",
        ToothLean = "tooth_lean",
        LinearPattern = "linear_pattern",
        GridPattern = "grid_pattern",
        CircularPattern = "circular_pattern",
        Counterbore = "counterbore",
        Countersink = "countersink",
        Torus = "torus",
        Pipe = "pipe",
        Loft = "loft",
        Hull = "hull",
        Sweep = "sweep",
        SweepBetween = "sweep_between",
        BeveledExtrude = "beveled_extrude",
        ThreadRidge = "thread_ridge",
        ShapeOperation = "shape_operation",
        Mirror = "mirror",
        Resize = "resize",
        Shell = "shell",
        Hollow = "hollow",
        Offset = "offset",
        Blend = "blend",
        ShellAround = "shell_around",
        Thicken = "thicken",
        Draft = "draft",
        Stretch = "stretch",
        MoveFaces = "move_faces",
        PushFaces = "push_faces",
        RoundFiltered = "round_filtered",
        ChamferFiltered = "chamfer_filtered",
        Concave = "concave",
        Convex = "convex",
        Straight = "straight",
        Curved = "curved",
        Along = "along",
        At = "at",
    }
}

/// Losses by whether a complete history avoids them
#[derive(Clone, Debug, Default)]
pub struct Losses {
    /// Those of forms that no history here can keep
    pub certain: Vec<Transfer>,
    /// Those of forms that only a stored body loses
    pub avoided: Vec<Transfer>,
}

impl Losses {
    /// Sorts the shared list of losses. A code that nobody listed here is a certain loss
    pub fn of(all: Vec<Transfer>) -> Self {
        let is_kept = |loss: &Transfer| Form::read(loss.reason).map(Form::fate) == Some(Fate::Kept);
        // a form that is built from others is only as good as all of them
        let refused: BTreeSet<String> = all
            .iter()
            .filter(|loss| !is_kept(loss))
            .map(|loss| loss.item.clone())
            .collect();
        let (avoided, certain) = all
            .into_iter()
            .partition(|loss| is_kept(loss) && !refused.contains(&loss.item));
        Self { certain, avoided }
    }

    /// The losses of an export that stores these features without their history
    pub fn after(self, stored: &BTreeSet<&Key>) -> Vec<Transfer> {
        let Self { certain, avoided } = self;
        let happened = avoided
            .into_iter()
            .filter(|loss| stored.iter().any(|key| key.as_str() == loss.item));
        certain.into_iter().chain(happened).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Fate, Form, Losses};
    use crate::{Origin, Outcome, Transfer};

    fn loss(item: &str, reason: &'static str) -> Transfer {
        super::super::evidence(
            item,
            "history",
            Origin::Authored,
            Outcome::Unsupported,
            reason,
        )
    }

    #[test]
    fn each_code_names_one_form() {
        for &(form, code) in Form::ALL {
            assert_eq!(Form::read(code), Some(form), "{code}");
        }
    }

    #[test]
    fn a_form_that_nobody_listed_is_lost() {
        let codes = ["revolve", "torus", "a_later_form"];
        let all = codes.map(|code| loss(code, code)).to_vec();
        let sorted = Losses::of(all);
        let items = |of: &[Transfer]| of.iter().map(|own| own.item.clone()).collect::<Vec<_>>();
        assert_eq!(items(&sorted.avoided), ["revolve"]);
        assert_eq!(items(&sorted.certain), ["torus", "a_later_form"]);
        assert_eq!(Form::Torus.fate(), Fate::Lost);
    }

    #[test]
    fn a_kept_form_is_lost_with_the_feature_that_is_stored() {
        let all = vec![loss("ring", "revolve"), loss("post", "cone")];
        let ring = "ring".parse().unwrap();
        let after = Losses::of(all).after(&[&ring].into_iter().collect());
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].item, "ring");
    }
}
