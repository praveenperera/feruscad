//! Where the knowledge about a design comes from, and what became of it on the way to a file
//!
//! These are two questions. A step that somebody wrote can be missing in a file, and a guess can get
//! there in full

use super::ids::ItemId;

/// Where the knowledge about something comes from
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// Whoever made the design said it
    Authored,
    /// It came from a file of another program, as finished as it was there
    Imported,
    /// Somebody or something read it out of finished shapes and sizes. Whoever made them may have
    /// meant something else
    Inferred,
    /// A program chose it, such as which sizes of a sketch to write down
    Generated,
}

impl Origin {
    /// Its name in a feature graph
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authored => "authored",
            Self::Imported => "imported",
            Self::Inferred => "inferred",
            Self::Generated => "generated",
        }
    }
}

/// What became of one thing on the way into a model or a file
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Outcome {
    /// It is there as it was
    Preserved,
    /// It is there in the words of the other format, and does the same
    Translated,
    /// It is there and a little off, such as flat facets for a round face
    Approximated,
    /// Only its result is there, which nobody can change by its sizes
    Fixed,
    /// The format has no words for it, or this program does not write them
    Unsupported,
    /// Nobody knows it
    Missing,
    /// It was there, and a change took it away
    Invalidated,
}

impl Outcome {
    /// Its name in a feature graph
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preserved => "preserved",
            Self::Translated => "translated",
            Self::Approximated => "approximated",
            Self::Fixed => "fixed",
            Self::Unsupported => "unsupported",
            Self::Missing => "missing",
            Self::Invalidated => "invalidated",
        }
    }

    /// Whether whoever opens the result has less than what was there
    pub fn is_loss(self) -> bool {
        !matches!(self, Self::Preserved | Self::Translated)
    }
}

/// A kind of knowledge about a design
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IntentKind {
    /// The finished faces
    Geometry,
    /// Where the copies of a part go
    Places,
    /// Which steps made the part, and in which order
    Features,
    /// The sketches with their rules
    Sketches,
    /// Named sizes and the equations between them
    Equations,
    /// Which values of a choice the model can take
    Choices,
    /// What holds the parts of an assembly together
    Mates,
    /// What the part has to do and how it is made
    Requirements,
    /// The verdicts about those
    Verdicts,
}

impl IntentKind {
    /// Its name in a feature graph
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Geometry => "geometry",
            Self::Places => "places",
            Self::Features => "features",
            Self::Sketches => "sketches",
            Self::Equations => "equations",
            Self::Choices => "choices",
            Self::Mates => "mates",
            Self::Requirements => "requirements",
            Self::Verdicts => "verdicts",
        }
    }
}

/// What became of one piece of knowledge about one thing
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// The kind of knowledge
    pub what: IntentKind,
    /// The thing that it is about
    pub of: ItemId,
    /// Where it came from
    pub origin: Origin,
    /// What became of it
    pub outcome: Outcome,
    /// Why, for a person
    pub why: String,
}

impl Transfer {
    /// Whether the model has only the selected value of a choice, while its other inputs still
    /// drive every step
    pub fn is_fixed_choice(&self) -> bool {
        self.what == IntentKind::Choices && self.outcome == Outcome::Fixed
    }

    /// Whether steps only have the present values of named sizes, while its other inputs still drive
    /// every step
    pub fn is_lost_size(&self) -> bool {
        self.what == IntentKind::Equations && self.outcome == Outcome::Fixed
    }
}
