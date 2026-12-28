//! A parametric model in JSON, and the way back to one that is checked

use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    Boolean, Check, Depth, EdgeName, FirstFeature, FirstWork, Key, ModelParts, Occurrence,
    OccurrenceFace, Operand, OutputFormat, Parameters, ParametricModel, PlannedFeature,
    PlannedLoop, PlannedMate, PlannedMateRule, PlannedOutput, PlannedPart, PlannedPoint,
    PlannedRequirement, PlannedRule, PlannedSketch, Support, Work,
};
use feruscad_kernel::{Affine, FaceName, FacePart, Placement, Solid, v2, v3};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};

use super::formula::FormulaText;
use super::solid::SolidText;
use super::words::{
    LimitWord, MeasurementWord, PlaneWord, PurposeWord, SchemaWord, StepOriginWord,
};
use super::{MAX_TOOL_DEPTH, ModelReadError, NotPortable};
use crate::json::{Name, Number};

/// Most parameters that need each other in a row. Working them out goes one call deeper for each
const MOST_IN_A_ROW: usize = 256;

/// All of a model but the answers to its requirements
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelText {
    name: Name,
    parameters: Vec<ParameterText>,
    parts: Vec<PartText>,
    occurrences: Vec<OccurrenceText>,
    mates: Vec<MateText>,
    requirements: Vec<RequirementText>,
    outputs: Vec<OutputText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParameterText {
    name: Name,
    formula: FormulaText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartText {
    name: Name,
    first: FirstText,
    then: Vec<StepText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstText {
    name: Name,
    work: FirstWorkText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum FirstWorkText {
    Pad {
        on: PlaneWord,
        sketch: SketchText,
        height: FormulaText,
        origin: StepOriginWord,
    },
    Imported(SolidText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepText {
    name: Name,
    origin: StepOriginWord,
    work: WorkText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WorkText {
    Join(OperandText),
    Cut(OperandText),
    Common(OperandText),
    Pad {
        on: SupportText,
        sketch: SketchText,
        height: FormulaText,
    },
    Pocket {
        on: SupportText,
        sketch: SketchText,
        depth: DepthText,
    },
    Round {
        edges: Vec<[FaceText; 2]>,
        radius: FormulaText,
    },
    Chamfer {
        edges: Vec<[FaceText; 2]>,
        size: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum OperandText {
    Prism {
        on: PlaneWord,
        sketch: SketchText,
        height: FormulaText,
    },
    // read one chain at a time so the tool limit applies before serde descends
    Construction(Box<RawValue>),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SupportText {
    Plane(PlaneWord),
    Face(FaceText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DepthText {
    Blind(FormulaText),
    AlongNormal(FormulaText),
    Through,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FaceText {
    feature: String,
    part: FacePartText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum FacePartText {
    All,
    Start,
    End,
    Side { n: usize, of: usize },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SketchText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<FormulaText>,
    points: Vec<PointText>,
    rules: Vec<RuleText>,
    outline: LoopText,
    holes: Vec<LoopText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointText {
    name: Name,
    near: [Number; 2],
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RuleText {
    At {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Coordinates {
        point: Name,
        x: FormulaText,
        y: FormulaText,
    },
    Horizontal {
        a: Name,
        b: Name,
    },
    Vertical {
        a: Name,
        b: Name,
    },
    Distance {
        a: Name,
        b: Name,
        length: FormulaText,
    },
    OnLine {
        point: Name,
        a: Name,
        b: Name,
    },
    EqualLength {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
    },
    Angle {
        a: Name,
        b: Name,
        c: Name,
        d: Name,
        angle: FormulaText,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum LoopText {
    Polygon(Vec<Name>),
    UnorientedPolygon(Vec<Name>),
    Circle { center: Name, radius: FormulaText },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceText {
    name: Name,
    part: Name,
    /// Where the x, y and z directions go, and then the move
    place: [Number; 12],
    is_held: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MateText {
    name: Name,
    stays: OccurrenceFaceText,
    moves: OccurrenceFaceText,
    rule: MateRuleText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceFaceText {
    of: Name,
    face: FaceText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MateRuleText {
    Coincident,
    Concentric,
    Distance(FormulaText),
    Angle(FormulaText),
}

/// A requirement in the archive, which is also what a verdict about it is bound to
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequirementText {
    name: Name,
    purpose: PurposeWord,
    reason: String,
    check: CheckText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum CheckText {
    Measured {
        part: Name,
        measurement: MeasurementWord,
        limit: LimitWord,
        size: FormulaText,
    },
    Formula {
        left: FormulaText,
        limit: LimitWord,
        right: FormulaText,
    },
    Diameter {
        part: Name,
        face: FaceText,
        limit: LimitWord,
        size: FormulaText,
    },
    Distance {
        part: Name,
        between: [FaceText; 2],
        limit: LimitWord,
        size: FormulaText,
    },
    Outside,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputText {
    name: Name,
    format: OutputFormatText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum OutputFormatText {
    Step(SchemaWord),
    FreeCad,
}

type Written<T> = Result<T, NotPortable>;
type Read<T> = Result<T, ModelReadError>;

/// Writes or reads every one of some things, and stops at the first that fails
fn each<A, B, E>(
    all: impl IntoIterator<Item = A>,
    with: impl FnMut(A) -> Result<B, E>,
) -> Result<Vec<B>, E> {
    all.into_iter().map(with).collect()
}

fn pair<A, B, E>(all: [A; 2], with: impl Fn(A) -> Result<B, E>) -> Result<[B; 2], E> {
    let [a, b] = all;
    Ok([with(a)?, with(b)?])
}

impl ModelText {
    /// `solids` has the text of each part that starts from an imported solid
    pub(super) fn of(
        model: &ParametricModel,
        mut solids: BTreeMap<Key, SolidText>,
    ) -> Written<Self> {
        Ok(Self {
            name: model.name().into(),
            parameters: each(model.parameters().formulas(), |(name, formula)| {
                Ok::<_, NotPortable>(ParameterText {
                    name: name.into(),
                    formula: FormulaText::of(formula)?,
                })
            })?,
            parts: each(model.parts(), |own| {
                PartText::of(own, &mut solids, MAX_TOOL_DEPTH)
            })?,
            occurrences: model.occurrences().iter().map(OccurrenceText::of).collect(),
            mates: each(model.mates(), MateText::of)?,
            requirements: each(model.requirements(), |(own, _)| RequirementText::of(own))?,
            outputs: model.outputs().iter().map(OutputText::of).collect(),
        })
    }

    /// The solids that the model starts from, by the part that has them
    pub(super) fn solids(&self) -> impl Iterator<Item = (&Key, &SolidText)> {
        self.parts.iter().filter_map(|own| match &own.first.work {
            FirstWorkText::Imported(solid) => Some((&own.name.0, solid)),
            FirstWorkText::Pad { .. } => None,
        })
    }

    /// The model with the solids that were read for it. Nobody has looked at its requirements yet
    pub(super) fn model(self, solids: &BTreeMap<Key, Arc<Solid>>) -> Read<ParametricModel> {
        let parameters = each(self.parameters, |own| {
            Ok::<_, ModelReadError>((own.name.0, own.formula.formula()?))
        })?;
        check_rows(&parameters)?;
        let parts = ModelParts {
            parameters: Parameters::new(parameters)?,
            parts: each(self.parts, |own| own.part(solids, MAX_TOOL_DEPTH))?,
            occurrences: each(self.occurrences, OccurrenceText::occurrence)?,
            mates: each(self.mates, MateText::mate)?,
            requirements: each(self.requirements, RequirementText::requirement)?,
            outputs: self.outputs.into_iter().map(OutputText::output).collect(),
        };
        Ok(ParametricModel::new(self.name.0, parts)?)
    }
}

/// Refuses parameters that need each other in a very long row, before anybody follows the row
fn check_rows(all: &[(Key, feruscad_files::parametric::Formula)]) -> Read<()> {
    let needs: BTreeMap<&Key, _> = all
        .iter()
        .map(|(name, own)| (name, own.parameters()))
        .collect();
    let mut wait: BTreeMap<&Key, usize> = BTreeMap::new();
    let mut waiting: BTreeMap<&Key, Vec<&Key>> = BTreeMap::new();
    for (name, own) in &needs {
        // one that is not there makes no row, and the model says later that it is missing
        let known: Vec<&Key> = own.iter().filter(|own| needs.contains_key(own)).collect();
        wait.insert(name, known.len());
        for need in known {
            waiting.entry(need).or_default().push(name);
        }
    }
    let free = wait.iter().filter(|own| *own.1 == 0);
    let mut ready: Vec<&Key> = free.map(|own| *own.0).collect();
    let mut left = needs.len();
    for _ in 0..MOST_IN_A_ROW {
        left -= ready.len();
        let mut next = Vec::new();
        for name in ready
            .into_iter()
            .flat_map(|own| waiting.remove(own))
            .flatten()
        {
            let count = wait.get_mut(name).expect("every parameter waits");
            *count -= 1;
            if *count == 0 {
                next.push(name);
            }
        }
        ready = next;
        if ready.is_empty() {
            break;
        }
    }
    // what is left goes in a circle or comes after a very long row
    if ready.is_empty() && left <= MOST_IN_A_ROW {
        Ok(())
    } else {
        Err(ModelReadError::LongRow)
    }
}

impl PartText {
    fn of(
        own: &PlannedPart,
        solids: &mut BTreeMap<Key, SolidText>,
        remaining: usize,
    ) -> Written<Self> {
        let work = match &own.first.work {
            FirstWork::Pad {
                on,
                sketch,
                height,
                origin,
            } => FirstWorkText::Pad {
                on: (*on).into(),
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
                origin: (*origin).into(),
            },
            FirstWork::Imported(_) => {
                let solid = solids.remove(&own.name);
                FirstWorkText::Imported(solid.ok_or_else(|| NotPortable::Solid {
                    part: own.name.clone(),
                })?)
            }
        };
        Ok(Self {
            name: (&own.name).into(),
            first: FirstText {
                name: (&own.first.name).into(),
                work,
            },
            then: each(&own.then, |step| StepText::of(step, remaining))?,
        })
    }

    fn part(self, solids: &BTreeMap<Key, Arc<Solid>>, remaining: usize) -> Read<PlannedPart> {
        let name = self.name.0;
        let work = match self.first.work {
            FirstWorkText::Pad {
                on,
                sketch,
                height,
                origin,
            } => FirstWork::Pad {
                on: on.into(),
                sketch: sketch.sketch()?,
                height: height.formula()?,
                origin: origin.into(),
            },
            FirstWorkText::Imported(_) => {
                let solid = solids.get(&name).cloned();
                let missing = || ModelReadError::NoSolid { part: name.clone() };
                FirstWork::Imported(solid.ok_or_else(missing)?)
            }
        };
        Ok(PlannedPart {
            name,
            first: FirstFeature {
                name: self.first.name.0,
                work,
            },
            then: each(self.then, |step| step.step(remaining))?,
        })
    }
}

impl StepText {
    fn of(own: &PlannedFeature, remaining: usize) -> Written<Self> {
        let edges = |all: &[EdgeName]| each(all, |own| pair(own.0.each_ref(), FaceText::of));
        let work = match &own.work {
            Work::Boolean { op, tool } => {
                let tool = match tool {
                    Operand::Prism { on, sketch, height } => OperandText::Prism {
                        on: (*on).into(),
                        sketch: SketchText::of(sketch)?,
                        height: FormulaText::of(height)?,
                    },
                    Operand::Construction(part) => {
                        let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
                        let nested = PartText::of(part, &mut BTreeMap::new(), next)?;
                        OperandText::Construction(
                            to_raw_value(&nested).map_err(|e| NotPortable::Text(e.to_string()))?,
                        )
                    }
                };
                match op {
                    Boolean::Join => WorkText::Join(tool),
                    Boolean::Cut => WorkText::Cut(tool),
                    Boolean::Common => WorkText::Common(tool),
                }
            }
            Work::Pad { on, sketch, height } => WorkText::Pad {
                on: SupportText::of(on)?,
                sketch: SketchText::of(sketch)?,
                height: FormulaText::of(height)?,
            },
            Work::Pocket { on, sketch, depth } => WorkText::Pocket {
                on: SupportText::of(on)?,
                sketch: SketchText::of(sketch)?,
                depth: match depth {
                    Depth::Blind(own) => DepthText::Blind(FormulaText::of(own)?),
                    Depth::AlongNormal(own) => DepthText::AlongNormal(FormulaText::of(own)?),
                    Depth::Through => DepthText::Through,
                },
            },
            Work::Round { edges: all, radius } => WorkText::Round {
                edges: edges(all)?,
                radius: FormulaText::of(radius)?,
            },
            Work::Chamfer { edges: all, size } => WorkText::Chamfer {
                edges: edges(all)?,
                size: FormulaText::of(size)?,
            },
        };
        Ok(Self {
            name: (&own.name).into(),
            origin: own.origin.into(),
            work,
        })
    }

    fn step(self, remaining: usize) -> Read<PlannedFeature> {
        let edges = |all: Vec<[FaceText; 2]>| {
            let all = all.into_iter();
            all.map(|own| EdgeName(own.map(FaceText::face))).collect()
        };
        let work = match self.work {
            WorkText::Join(tool) => tool.boolean(Boolean::Join, remaining)?,
            WorkText::Cut(tool) => tool.boolean(Boolean::Cut, remaining)?,
            WorkText::Common(tool) => tool.boolean(Boolean::Common, remaining)?,
            WorkText::Pad { on, sketch, height } => Work::Pad {
                on: on.support(),
                sketch: sketch.sketch()?,
                height: height.formula()?,
            },
            WorkText::Pocket { on, sketch, depth } => Work::Pocket {
                on: on.support(),
                sketch: sketch.sketch()?,
                depth: match depth {
                    DepthText::Blind(own) => Depth::Blind(own.formula()?),
                    DepthText::AlongNormal(own) => Depth::AlongNormal(own.formula()?),
                    DepthText::Through => Depth::Through,
                },
            },
            WorkText::Round { edges: all, radius } => Work::Round {
                edges: edges(all),
                radius: radius.formula()?,
            },
            WorkText::Chamfer { edges: all, size } => Work::Chamfer {
                edges: edges(all),
                size: size.formula()?,
            },
        };
        Ok(PlannedFeature {
            name: self.name.0,
            work,
            origin: self.origin.into(),
        })
    }
}

impl OperandText {
    fn boolean(self, op: Boolean, remaining: usize) -> Read<Work> {
        let tool = match self {
            Self::Prism { on, sketch, height } => Operand::Prism {
                on: on.into(),
                sketch: sketch.sketch()?,
                height: height.formula()?,
            },
            Self::Construction(raw) => {
                let next = remaining
                    .checked_sub(1)
                    .ok_or(ModelReadError::ToolNesting)?;
                let part: PartText = serde_json::from_str(raw.get())
                    .map_err(|e| ModelReadError::Text(e.to_string()))?;
                drop(raw);
                Operand::Construction(Box::new(part.part(&BTreeMap::new(), next)?))
            }
        };
        Ok(Work::Boolean { op, tool })
    }
}

impl SupportText {
    fn of(own: &Support) -> Written<Self> {
        Ok(match own {
            Support::Plane(own) => Self::Plane((*own).into()),
            Support::Face(own) => Self::Face(FaceText::of(own)?),
        })
    }

    fn support(self) -> Support {
        match self {
            Self::Plane(own) => Support::Plane(own.into()),
            Self::Face(own) => Support::Face(own.face()),
        }
    }
}

impl FaceText {
    fn of(own: &FaceName) -> Written<Self> {
        Ok(Self {
            feature: own.feature_name().into(),
            part: match own.selection() {
                FacePart::All => FacePartText::All,
                FacePart::Start => FacePartText::Start,
                FacePart::End => FacePartText::End,
                FacePart::Side { n, of } => FacePartText::Side { n, of },
            },
        })
    }

    fn face(self) -> FaceName {
        let own = FaceName::feature(&self.feature);
        match self.part {
            FacePartText::All => own,
            FacePartText::Start => own.start(),
            FacePartText::End => own.end(),
            FacePartText::Side { n, of } => own.side(n, of),
        }
    }
}

impl SketchText {
    fn of(own: &PlannedSketch) -> Written<Self> {
        let point = |own: &PlannedPoint| PointText {
            name: (&own.name).into(),
            near: [Number(own.near.x), Number(own.near.y)],
        };
        Ok(Self {
            offset: own.offset().map(FormulaText::of).transpose()?,
            points: own.points().iter().map(point).collect(),
            rules: each(own.rules(), RuleText::of)?,
            outline: LoopText::of(own.outline())?,
            holes: each(own.holes(), LoopText::of)?,
        })
    }

    fn sketch(self) -> Read<PlannedSketch> {
        let point = |own: PointText| PlannedPoint {
            name: own.name.0,
            near: v2(own.near[0].0, own.near[1].0),
        };
        let sketch = PlannedSketch::new(
            self.points.into_iter().map(point).collect(),
            each(self.rules, RuleText::rule)?,
            self.outline.outline()?,
            each(self.holes, LoopText::outline)?,
        )?;
        Ok(match self.offset {
            Some(offset) => sketch.with_offset(offset.formula()?),
            None => sketch,
        })
    }
}

impl RuleText {
    fn of(own: &PlannedRule) -> Written<Self> {
        Ok(match own {
            PlannedRule::At { point, x, y } => Self::At {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Coordinates { point, x, y } => Self::Coordinates {
                point: point.into(),
                x: FormulaText::of(x)?,
                y: FormulaText::of(y)?,
            },
            PlannedRule::Horizontal { a, b } => Self::Horizontal {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Vertical { a, b } => Self::Vertical {
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::Distance { a, b, length } => Self::Distance {
                a: a.into(),
                b: b.into(),
                length: FormulaText::of(length)?,
            },
            PlannedRule::OnLine { point, a, b } => Self::OnLine {
                point: point.into(),
                a: a.into(),
                b: b.into(),
            },
            PlannedRule::EqualLength { a, b, c, d } => Self::EqualLength {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
            },
            PlannedRule::Angle { a, b, c, d, angle } => Self::Angle {
                a: a.into(),
                b: b.into(),
                c: c.into(),
                d: d.into(),
                angle: FormulaText::of(angle)?,
            },
        })
    }

    fn rule(self) -> Read<PlannedRule> {
        Ok(match self {
            Self::At { point, x, y } => PlannedRule::At {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Coordinates { point, x, y } => PlannedRule::Coordinates {
                point: point.0,
                x: x.formula()?,
                y: y.formula()?,
            },
            Self::Horizontal { a, b } => PlannedRule::Horizontal { a: a.0, b: b.0 },
            Self::Vertical { a, b } => PlannedRule::Vertical { a: a.0, b: b.0 },
            Self::Distance { a, b, length } => PlannedRule::Distance {
                a: a.0,
                b: b.0,
                length: length.formula()?,
            },
            Self::OnLine { point, a, b } => PlannedRule::OnLine {
                point: point.0,
                a: a.0,
                b: b.0,
            },
            Self::EqualLength { a, b, c, d } => PlannedRule::EqualLength {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            Self::Angle { a, b, c, d, angle } => PlannedRule::Angle {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
                angle: angle.formula()?,
            },
        })
    }
}

impl LoopText {
    fn of(own: &PlannedLoop) -> Written<Self> {
        Ok(match own {
            PlannedLoop::UnorientedPolygon(points) => {
                Self::UnorientedPolygon(points.iter().map(Name::from).collect())
            }
            PlannedLoop::Polygon(points) => Self::Polygon(points.iter().map(Name::from).collect()),
            PlannedLoop::Circle { center, radius } => Self::Circle {
                center: center.into(),
                radius: FormulaText::of(radius)?,
            },
        })
    }

    fn outline(self) -> Read<PlannedLoop> {
        Ok(match self {
            Self::UnorientedPolygon(points) => {
                PlannedLoop::UnorientedPolygon(points.into_iter().map(|own| own.0).collect())
            }
            Self::Polygon(points) => {
                PlannedLoop::Polygon(points.into_iter().map(|own| own.0).collect())
            }
            Self::Circle { center, radius } => PlannedLoop::Circle {
                center: center.0,
                radius: radius.formula()?,
            },
        })
    }
}

impl OccurrenceText {
    fn of(own: &Occurrence) -> Self {
        Self {
            name: (&own.name).into(),
            part: (&own.part).into(),
            place: own.place.numbers().map(Number),
            is_held: own.is_held,
        }
    }

    fn occurrence(self) -> Read<Occurrence> {
        let [xx, xy, xz, yx, yy, yz, zx, zy, zz, x, y, z] = self.place.map(|own| own.0);
        let map = Affine {
            x: v3(xx, xy, xz),
            y: v3(yx, yy, yz),
            z: v3(zx, zy, zz),
            origin: v3(x, y, z),
        };
        let place = Placement::new(map).map_err(|why| ModelReadError::Place {
            occurrence: self.name.0.clone(),
            why,
        })?;
        Ok(Occurrence {
            name: self.name.0,
            part: self.part.0,
            place,
            is_held: self.is_held,
        })
    }
}

impl MateText {
    fn of(own: &PlannedMate) -> Written<Self> {
        let side = |own: &OccurrenceFace| {
            Ok::<_, NotPortable>(OccurrenceFaceText {
                of: (&own.of).into(),
                face: FaceText::of(&own.face)?,
            })
        };
        Ok(Self {
            name: (&own.name).into(),
            stays: side(&own.stays)?,
            moves: side(&own.moves)?,
            rule: match &own.rule {
                PlannedMateRule::Coincident => MateRuleText::Coincident,
                PlannedMateRule::Concentric => MateRuleText::Concentric,
                PlannedMateRule::Distance(own) => MateRuleText::Distance(FormulaText::of(own)?),
                PlannedMateRule::Angle(own) => MateRuleText::Angle(FormulaText::of(own)?),
            },
        })
    }

    fn mate(self) -> Read<PlannedMate> {
        let side = |own: OccurrenceFaceText| OccurrenceFace {
            of: own.of.0,
            face: own.face.face(),
        };
        Ok(PlannedMate {
            name: self.name.0,
            stays: side(self.stays),
            moves: side(self.moves),
            rule: match self.rule {
                MateRuleText::Coincident => PlannedMateRule::Coincident,
                MateRuleText::Concentric => PlannedMateRule::Concentric,
                MateRuleText::Distance(own) => PlannedMateRule::Distance(own.formula()?),
                MateRuleText::Angle(own) => PlannedMateRule::Angle(own.formula()?),
            },
        })
    }
}

impl RequirementText {
    pub(super) fn of(own: &PlannedRequirement) -> Written<Self> {
        let check = match &own.check {
            Check::Formula { left, limit, right } => CheckText::Formula {
                left: FormulaText::of(left)?,
                limit: (*limit).into(),
                right: FormulaText::of(right)?,
            },
            Check::Measured {
                part,
                measurement,
                limit,
                size,
            } => CheckText::Measured {
                part: part.into(),
                measurement: (*measurement).into(),
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Diameter {
                part,
                face,
                limit,
                size,
            } => CheckText::Diameter {
                part: part.into(),
                face: FaceText::of(face)?,
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Distance {
                part,
                between,
                limit,
                size,
            } => CheckText::Distance {
                part: part.into(),
                between: pair(between.each_ref(), FaceText::of)?,
                limit: (*limit).into(),
                size: FormulaText::of(size)?,
            },
            Check::Outside => CheckText::Outside,
        };
        Ok(Self {
            name: (&own.name).into(),
            purpose: own.purpose.into(),
            reason: own.reason.clone(),
            check,
        })
    }

    fn requirement(self) -> Read<PlannedRequirement> {
        let check = match self.check {
            CheckText::Formula { left, limit, right } => Check::Formula {
                left: left.formula()?,
                limit: limit.into(),
                right: right.formula()?,
            },
            CheckText::Measured {
                part,
                measurement,
                limit,
                size,
            } => Check::Measured {
                part: part.0,
                measurement: measurement.into(),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Diameter {
                part,
                face,
                limit,
                size,
            } => Check::Diameter {
                part: part.0,
                face: face.face(),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Distance {
                part,
                between,
                limit,
                size,
            } => Check::Distance {
                part: part.0,
                between: between.map(FaceText::face),
                limit: limit.into(),
                size: size.formula()?,
            },
            CheckText::Outside => Check::Outside,
        };
        Ok(PlannedRequirement {
            name: self.name.0,
            purpose: self.purpose.into(),
            reason: self.reason,
            check,
        })
    }
}

impl OutputText {
    fn of(own: &PlannedOutput) -> Self {
        Self {
            name: (&own.name).into(),
            format: match own.format {
                OutputFormat::Step(own) => OutputFormatText::Step(own.into()),
                OutputFormat::FreeCad => OutputFormatText::FreeCad,
            },
        }
    }

    fn output(self) -> PlannedOutput {
        PlannedOutput {
            name: self.name.0,
            format: match self.format {
                OutputFormatText::Step(own) => OutputFormat::Step(own.into()),
                OutputFormatText::FreeCad => OutputFormat::FreeCad,
            },
        }
    }
}
