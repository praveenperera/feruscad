//! Seams that cut a part into pieces for the bed.

use feruscad_files::parametric::{
    Picked, PlannedJoint, PlannedSeam, PlannedSeams, PlannedSplit, SeamCountError, SeamJoint,
    SeamSpan,
};

use super::*;

archived! {
    enum SeamsText for PlannedSeams {
        Listed(all: Vec<SeamText>),
        Even { pieces: FormulaText, seam: Box<SeamText>, span: Box<SpanText> },
    }

    struct SeamText for PlannedSeam {
        plane: PlaneText,
        joint: PickedText<JointText>,
    }

    enum SpanText for SeamSpan {
        Turned { axis: AxisWord, angles: [FormulaText; 2] },
        Shifted(ends: [[FormulaText; 3]; 2]),
    }
}

type JointText = SeamJoint<FormulaText, DirectionText>;

impl Text for JointText {
    type Own = PlannedJoint;

    fn of(own: &PlannedJoint, room: Room) -> Written<Self> {
        own.try_map(|f| Text::of(f, room), |d| Text::of(d, room))
    }
    fn own(self, room: Room) -> Read<PlannedJoint> {
        self.try_map(|f| Ok(f.formula()?), |d| d.clone().own(room))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PickedText<T> {
    index: FormulaText,
    options: Vec<T>,
}

impl<T: Text> Text for PickedText<T> {
    type Own = Picked<T::Own>;

    fn of(own: &Self::Own, room: Room) -> Written<Self> {
        Ok(Self {
            index: Text::of(&own.index, room)?,
            options: each(own.options(), room)?,
        })
    }
    fn own(self, room: Room) -> Read<Self::Own> {
        sound(Picked::new(self.index.own(room)?, self.options.own(room)?))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitText {
    seams: SeamsText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    most_reach: Option<PickedText<Option<FormulaText>>>,
}

impl Text for SplitText {
    type Own = PlannedSplit;

    fn of(own: &PlannedSplit, room: Room) -> Written<Self> {
        Ok(Self {
            seams: Text::of(own.seams(), room)?,
            most_reach: Text::of(&own.most_reach, room)?,
        })
    }
    fn own(self, room: Room) -> Read<PlannedSplit> {
        let mut split = sound(PlannedSplit::new(self.seams.own(room)?))?;
        split.most_reach = self.most_reach.own(room)?;
        Ok(split)
    }
}

fn sound<T>(made: Result<T, SeamCountError>) -> Read<T> {
    made.map_err(|why| ModelReadError::Text(why.to_string()))
}
