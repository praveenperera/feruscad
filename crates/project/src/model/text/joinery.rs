use super::*;
use feruscad_files::parametric::joinery::{Change, Joinery, Output, Side, Spec, Wall};

type Nested = Box<RawValue>;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum JoineryText {
    Stock(Box<OperandText>),
    Part {
        name: Name,
        bodies: Vec<(Name, Nested)>,
        place: TransformText,
    },
    Pin {
        stock: Nested,
        on: PlaneText,
        at: [FormulaText; 2],
        diameter: FormulaText,
        depth: FormulaText,
    },
    Lap {
        stock: Nested,
        side: Side,
        at: PlaneText,
        end: PlaneText,
        wall: Wall<FaceText, DirectionText, FormulaText>,
        thickness: FormulaText,
        clearance: FormulaText,
        cut: FormulaText,
        tip: FormulaText,
    },
    Joint {
        spec: Box<Spec<FormulaText>>,
        output: Output,
        changes: Vec<Change<Nested, FormulaText, TransformText>>,
    },
    Move {
        stock: Nested,
        by: TransformText,
    },
    Join(Nested, Nested),
    Cut(Nested, Nested),
    Common(Nested, Nested),
}

impl JoineryText {
    pub(super) fn of(body: &Joinery, remaining: usize) -> Written<Self> {
        let nested = |body: &Joinery| {
            let next = remaining.checked_sub(1).ok_or(NotPortable::ToolNesting)?;
            to_raw_value(&Self::of(body, next)?).map_err(|e| NotPortable::Text(e.to_string()))
        };
        let write = |spec: &Spec<_>| spec.try_map(|_, _, f| FormulaText::of(f)).map(Box::new);
        Ok(match body {
            Joinery::Stock(stock) => Self::Stock(Box::new(OperandText::of(stock, remaining)?)),
            Joinery::Part {
                name,
                bodies,
                place,
            } => Self::Part {
                name: Name(name.clone()),
                bodies: each(bodies, |(key, body)| {
                    Ok::<_, NotPortable>((Name(key.clone()), nested(body)?))
                })?,
                place: TransformText::of(place)?,
            },
            Joinery::Pin {
                stock,
                on,
                at,
                diameter,
                depth,
            } => Self::Pin {
                stock: nested(stock)?,
                on: PlaneText::of(on)?,
                at: pair(at.each_ref(), FormulaText::of)?,
                diameter: FormulaText::of(diameter)?,
                depth: FormulaText::of(depth)?,
            },
            Joinery::Lap {
                stock,
                side,
                at,
                end,
                wall,
                thickness,
                clearance,
                cut,
                tip,
            } => Self::Lap {
                stock: nested(stock)?,
                side: *side,
                at: PlaneText::of(at)?,
                end: PlaneText::of(end)?,
                wall: match wall {
                    Wall::Named(face) => Wall::Named(FaceText::of(face)?),
                    Wall::Facing(d, off) => {
                        Wall::Facing(DirectionText::of(d)?, FormulaText::of(off)?)
                    }
                },
                thickness: FormulaText::of(thickness)?,
                clearance: FormulaText::of(clearance)?,
                cut: FormulaText::of(cut)?,
                tip: FormulaText::of(tip)?,
            },
            Joinery::Joint {
                spec,
                output,
                changes,
            } => Self::Joint {
                spec: write(spec)?,
                output: *output,
                changes: each(changes, |change| {
                    Ok::<_, NotPortable>(match change {
                        Change::Join(tool) => Change::Join(nested(tool)?),
                        Change::Cut(tool) => Change::Cut(nested(tool)?),
                        Change::Latch { spec, place } => Change::Latch {
                            spec: write(spec)?,
                            place: TransformText::of(place)?,
                        },
                    })
                })?,
            },
            Joinery::Move { stock, by } => Self::Move {
                stock: nested(stock)?,
                by: TransformText::of(by)?,
            },
            Joinery::Boolean { base, op, tool } => {
                let (a, b) = (nested(base)?, nested(tool)?);
                match op {
                    Boolean::Join => Self::Join(a, b),
                    Boolean::Cut => Self::Cut(a, b),
                    Boolean::Common => Self::Common(a, b),
                }
            }
        })
    }

    pub(super) fn body(self, remaining: usize) -> Read<Joinery> {
        let nested = |raw: Nested| {
            let next = remaining
                .checked_sub(1)
                .ok_or(ModelReadError::ToolNesting)?;
            let text: Self =
                serde_json::from_str(raw.get()).map_err(|e| ModelReadError::Text(e.to_string()))?;
            text.body(next)
        };
        let read = |spec: &Spec<FormulaText>| spec.try_map(|_, _, f| f.formula()).map(Box::new);
        let boolean = |op, base, tool| {
            Ok::<_, ModelReadError>(Joinery::Boolean {
                op,
                base: Box::new(nested(base)?),
                tool: Box::new(nested(tool)?),
            })
        };
        Ok(match self {
            Self::Stock(stock) => Joinery::Stock(Box::new(stock.operand(remaining)?)),
            Self::Part {
                name,
                bodies,
                place,
            } => Joinery::Part {
                name: name.0,
                bodies: each(bodies, |(key, body)| {
                    Ok::<_, ModelReadError>((key.0, nested(body)?))
                })?,
                place: place.motion()?,
            },
            Self::Pin {
                stock,
                on,
                at,
                diameter,
                depth,
            } => Joinery::Pin {
                stock: Box::new(nested(stock)?),
                on: on.plane(None)?,
                at: pair(at.each_ref(), FormulaText::formula)?,
                diameter: diameter.formula()?,
                depth: depth.formula()?,
            },
            Self::Lap {
                stock,
                side,
                at,
                end,
                wall,
                thickness,
                clearance,
                cut,
                tip,
            } => Joinery::Lap {
                stock: Box::new(nested(stock)?),
                side,
                at: at.plane(None)?,
                end: end.plane(None)?,
                wall: match wall {
                    Wall::Named(face) => Wall::Named(face.face()),
                    Wall::Facing(d, off) => Wall::Facing(d.direction()?, off.formula()?),
                },
                thickness: thickness.formula()?,
                clearance: clearance.formula()?,
                cut: cut.formula()?,
                tip: tip.formula()?,
            },
            Self::Joint {
                spec,
                output,
                changes,
            } => Joinery::Joint {
                spec: read(&spec)?,
                output,
                changes: each(changes, |change| {
                    Ok::<_, ModelReadError>(match change {
                        Change::Join(tool) => Change::Join(nested(tool)?),
                        Change::Cut(tool) => Change::Cut(nested(tool)?),
                        Change::Latch { spec, place } => Change::Latch {
                            spec: read(&spec)?,
                            place: place.motion()?,
                        },
                    })
                })?,
            },
            Self::Move { stock, by } => Joinery::Move {
                stock: Box::new(nested(stock)?),
                by: by.motion()?,
            },
            Self::Join(a, b) => boolean(Boolean::Join, a, b)?,
            Self::Cut(a, b) => boolean(Boolean::Cut, a, b)?,
            Self::Common(a, b) => boolean(Boolean::Common, a, b)?,
        })
    }
}
