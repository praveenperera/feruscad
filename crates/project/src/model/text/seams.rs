//! Seams that cut a part into pieces for the bed.
use super::shapes::{point, point_text};
use super::*;
use crate::model::words::AxisWord;
use feruscad_files::parametric::{
    Picked, PlannedJoint, PlannedSeam, PlannedSeams, PlannedSplit, SeamCountError, SeamJoint,
    SeamSpan,
};

fn sound<T>(made: Result<T, SeamCountError>) -> Read<T> {
    made.map_err(|why| ModelReadError::Text(why.to_string()))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PickedText<T> {
    index: FormulaText,
    options: Vec<T>,
}
impl<T> PickedText<T> {
    fn of<A>(own: &Picked<A>, with: impl Fn(&A) -> Written<T>) -> Written<Self> {
        Ok(Self {
            index: FormulaText::of(&own.index)?,
            options: each(own.options(), with)?,
        })
    }
    fn picked<A>(self, with: impl Fn(T) -> Read<A>) -> Read<Picked<A>> {
        sound(Picked::new(
            self.index.formula()?,
            each(self.options, with)?,
        ))
    }
}

type JointText = SeamJoint<FormulaText, DirectionText>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeamText {
    plane: PlaneText,
    joint: PickedText<JointText>,
}
impl SeamText {
    fn of(own: &PlannedSeam) -> Written<Self> {
        Ok(Self {
            plane: PlaneText::of(&own.plane)?,
            joint: PickedText::of(&own.joint, |j: &PlannedJoint| {
                j.try_map(|f| Ok(FormulaText::of(f)?), DirectionText::of)
            })?,
        })
    }
    fn seam(self) -> Read<PlannedSeam> {
        Ok(PlannedSeam {
            plane: self.plane.plane(None)?,
            joint: self
                .joint
                .picked(|j| j.try_map(|f| Ok(f.formula()?), |d| d.clone().direction()))?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SpanText {
    Turned {
        axis: AxisWord,
        angles: [FormulaText; 2],
    },
    Shifted([[FormulaText; 3]; 2]),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum SeamsText {
    Listed(Vec<SeamText>),
    Even {
        pieces: FormulaText,
        seam: Box<SeamText>,
        span: SpanText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SplitText {
    seams: SeamsText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    most_reach: Option<PickedText<Option<FormulaText>>>,
}
impl SplitText {
    pub(super) fn of(own: &PlannedSplit) -> Written<Self> {
        Ok(Self {
            seams: match own.seams() {
                PlannedSeams::Listed(all) => SeamsText::Listed(each(all, SeamText::of)?),
                PlannedSeams::Even { pieces, seam, span } => SeamsText::Even {
                    pieces: FormulaText::of(pieces)?,
                    seam: Box::new(SeamText::of(seam)?),
                    span: match span.as_ref() {
                        SeamSpan::Turned { axis, angles } => SpanText::Turned {
                            axis: (*axis).into(),
                            angles: pair(angles.each_ref(), FormulaText::of)?,
                        },
                        SeamSpan::Shifted(ends) => {
                            SpanText::Shifted(pair(ends.each_ref(), point_text)?)
                        }
                    },
                },
            },
            most_reach: own
                .most_reach
                .as_ref()
                .map(|reach| {
                    PickedText::of(reach, |f| {
                        Ok(f.as_ref().map(FormulaText::of).transpose()?)
                    })
                })
                .transpose()?,
        })
    }
    pub(super) fn split(self) -> Read<PlannedSplit> {
        let seams = match self.seams {
            SeamsText::Listed(all) => PlannedSeams::Listed(each(all, SeamText::seam)?),
            SeamsText::Even { pieces, seam, span } => PlannedSeams::Even {
                pieces: pieces.formula()?,
                seam: Box::new(seam.seam()?),
                span: Box::new(match span {
                    SpanText::Turned { axis, angles } => SeamSpan::Turned {
                        axis: axis.into(),
                        angles: pair(angles, |f| f.formula())?,
                    },
                    SpanText::Shifted(ends) => SeamSpan::Shifted(pair(ends, point)?),
                }),
            },
        };
        let mut split = sound(PlannedSplit::new(seams))?;
        split.most_reach = self
            .most_reach
            .map(|reach| reach.picked(|f| Ok(f.map(|f| f.formula()).transpose()?)))
            .transpose()?;
        Ok(split)
    }
}
