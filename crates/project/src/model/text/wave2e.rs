//! Archive forms use the same formula, sketch and tool limits as classic features.
use super::*;
use advanced::{FilterText, local_sketch};
use shapes::{point, point_text};
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RecipeText {
    name: Name,
    source: Source,
    edits: Vec<(Name, Edit)>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Stock {
        operand: OperandText,
    },
    RoundedPipe {
        points: Vec<[FormulaText; 3]>,
        bend: FormulaText,
        profile: SketchText,
    },
    ExtrudeTo {
        on: PlaneText,
        sketch: SketchText,
        target: OperandText,
        into: FormulaText,
    },
    Minkowski {
        left: OperandText,
        right: OperandText,
    },
    Bar {
        from: [FormulaText; 3],
        to: [FormulaText; 3],
        radius: FormulaText,
    },
    Frame {
        points: Vec<[FormulaText; 3]>,
        bars: Vec<(usize, usize)>,
        radius: FormulaText,
    },
    Roof {
        sketch: SketchText,
        angle: FormulaText,
    },
    GearDrive {
        teeth: FormulaText,
        rack: FormulaText,
        module: FormulaText,
        thickness: FormulaText,
        backlash: FormulaText,
    },
    StepDrive {
        steps: FormulaText,
        distance: FormulaText,
        pin: FormulaText,
    },
    PlanetaryGears {
        sun: FormulaText,
        planet: FormulaText,
        planets: FormulaText,
        module: FormulaText,
        thickness: FormulaText,
        backlash: FormulaText,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
    Split {
        plane: PlaneText,
        positive: bool,
    },
    FilletEach {
        rounds: Vec<(Vec<FilterText>, FormulaText)>,
    },
    VaryingFillet {
        filter: Vec<FilterText>,
        stops: Vec<(FormulaText, FormulaText)>,
    },
    UnevenChamfer {
        filter: Vec<FilterText>,
        reference: FaceText,
        on: FormulaText,
        across: FormulaText,
    },
    RemoveFaces {
        faces: Vec<FaceText>,
    },
    Raised {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        depth: FormulaText,
        plane: PlaneText,
    },
    Engraved {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        depth: FormulaText,
        plane: PlaneText,
    },
    Pierced {
        text: String,
        font: Vec<u8>,
        height: FormulaText,
        plane: PlaneText,
    },
}
impl RecipeText {
    pub(super) fn of(part: &PlannedPart) -> Written<Option<Self>> {
        let Some(body) = part.wave2e_body() else {
            return Ok(None);
        };
        let value = &body.first;
        let source = if let Some((operand,)) = value.as_stock() {
            Source::Stock {
                operand: OperandText::of(operand, MAX_TOOL_DEPTH)?,
            }
        } else if let Some((points, bend, profile)) = value.as_rounded_pipe() {
            Source::RoundedPipe {
                points: each(points, point_text)?,
                bend: FormulaText::of(bend)?,
                profile: SketchText::of(profile)?,
            }
        } else if let Some((on, sketch, target, into)) = value.as_extrude_to() {
            Source::ExtrudeTo {
                on: PlaneText::of(on)?,
                sketch: SketchText::of(sketch)?,
                target: OperandText::of(target, MAX_TOOL_DEPTH)?,
                into: FormulaText::of(into)?,
            }
        } else if let Some((left, right)) = value.as_minkowski() {
            Source::Minkowski {
                left: OperandText::of(left, MAX_TOOL_DEPTH)?,
                right: OperandText::of(right, MAX_TOOL_DEPTH)?,
            }
        } else if let Some((from, to, radius)) = value.as_bar() {
            Source::Bar {
                from: point_text(from)?,
                to: point_text(to)?,
                radius: FormulaText::of(radius)?,
            }
        } else if let Some((points, bars, radius)) = value.as_frame() {
            Source::Frame {
                points: each(points, point_text)?,
                bars: bars.clone(),
                radius: FormulaText::of(radius)?,
            }
        } else if let Some((sketch, angle)) = value.as_roof() {
            Source::Roof {
                sketch: SketchText::of(sketch)?,
                angle: FormulaText::of(angle)?,
            }
        } else if let Some((teeth, rack, module, thickness, backlash)) = value.as_gear_drive() {
            Source::GearDrive {
                teeth: FormulaText::of(teeth)?,
                rack: FormulaText::of(rack)?,
                module: FormulaText::of(module)?,
                thickness: FormulaText::of(thickness)?,
                backlash: FormulaText::of(backlash)?,
            }
        } else if let Some((steps, distance, pin)) = value.as_step_drive() {
            Source::StepDrive {
                steps: FormulaText::of(steps)?,
                distance: FormulaText::of(distance)?,
                pin: FormulaText::of(pin)?,
            }
        } else if let Some((sun, planet, planets, module, thickness, backlash)) =
            value.as_planetary_gears()
        {
            Source::PlanetaryGears {
                sun: FormulaText::of(sun)?,
                planet: FormulaText::of(planet)?,
                planets: FormulaText::of(planets)?,
                module: FormulaText::of(module)?,
                thickness: FormulaText::of(thickness)?,
                backlash: FormulaText::of(backlash)?,
            }
        } else {
            return Err(NotPortable::Text("unknown kernel feature".into()));
        };
        let edits = each(&body.then, |(name, value)| {
            let edit = if let Some((plane, positive)) = value.as_split() {
                Edit::Split {
                    plane: PlaneText::of(plane)?,
                    positive: *positive,
                }
            } else if let Some((rounds,)) = value.as_fillet_each() {
                Edit::FilletEach {
                    rounds: each(rounds, |(f, r)| {
                        Ok::<_, NotPortable>((each(f, FilterText::of)?, FormulaText::of(r)?))
                    })?,
                }
            } else if let Some((filter, stops)) = value.as_varying_fillet() {
                Edit::VaryingFillet {
                    filter: each(filter, FilterText::of)?,
                    stops: each(stops, |(s, r)| {
                        Ok::<_, NotPortable>((FormulaText::of(s)?, FormulaText::of(r)?))
                    })?,
                }
            } else if let Some((filter, reference, on, across)) = value.as_uneven_chamfer() {
                Edit::UnevenChamfer {
                    filter: each(filter, FilterText::of)?,
                    reference: FaceText::of(reference)?,
                    on: FormulaText::of(on)?,
                    across: FormulaText::of(across)?,
                }
            } else if let Some((faces,)) = value.as_remove_faces() {
                Edit::RemoveFaces {
                    faces: each(faces, FaceText::of)?,
                }
            } else if let Some((text, font, height, depth, plane)) = value.as_raised() {
                Edit::Raised {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    depth: FormulaText::of(depth)?,
                    plane: PlaneText::of(plane)?,
                }
            } else if let Some((text, font, height, depth, plane)) = value.as_engraved() {
                Edit::Engraved {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    depth: FormulaText::of(depth)?,
                    plane: PlaneText::of(plane)?,
                }
            } else if let Some((text, font, height, plane)) = value.as_pierced() {
                Edit::Pierced {
                    text: text.clone(),
                    font: font.clone(),
                    height: FormulaText::of(height)?,
                    plane: PlaneText::of(plane)?,
                }
            } else {
                return Err(NotPortable::Text("unknown kernel feature".into()));
            };
            Ok::<_, NotPortable>((name.into(), edit))
        })?;
        Ok(Some(Self {
            name: (&body.name).into(),
            source,
            edits,
        }))
    }
    pub(super) fn part(self, name: Key) -> Read<PlannedPart> {
        let value = self.source;
        let source = match value {
            Source::Stock { operand } => PlannedPart::stock(operand.operand(MAX_TOOL_DEPTH)?),
            Source::RoundedPipe {
                points,
                bend,
                profile,
            } => PlannedPart::rounded_pipe(
                each(points, point)?,
                bend.formula()?,
                local_sketch(profile)?,
            ),
            Source::ExtrudeTo {
                on,
                sketch,
                target,
                into,
            } => PlannedPart::extrude_to(
                on.plane(None)?,
                local_sketch(sketch)?,
                target.operand(MAX_TOOL_DEPTH)?,
                into.formula()?,
            ),
            Source::Minkowski { left, right } => PlannedPart::minkowski(
                left.operand(MAX_TOOL_DEPTH)?,
                right.operand(MAX_TOOL_DEPTH)?,
            ),
            Source::Bar { from, to, radius } => {
                PlannedPart::bar(point(from)?, point(to)?, radius.formula()?)
            }
            Source::Frame {
                points,
                bars,
                radius,
            } => PlannedPart::frame(each(points, point)?, bars, radius.formula()?),
            Source::Roof { sketch, angle } => {
                PlannedPart::roof(local_sketch(sketch)?, angle.formula()?)
            }
            Source::GearDrive {
                teeth,
                rack,
                module,
                thickness,
                backlash,
            } => PlannedPart::gear_drive(
                teeth.formula()?,
                rack.formula()?,
                module.formula()?,
                thickness.formula()?,
                backlash.formula()?,
            ),
            Source::StepDrive {
                steps,
                distance,
                pin,
            } => PlannedPart::step_drive(steps.formula()?, distance.formula()?, pin.formula()?),
            Source::PlanetaryGears {
                sun,
                planet,
                planets,
                module,
                thickness,
                backlash,
            } => PlannedPart::planetary_gears(
                sun.formula()?,
                planet.formula()?,
                planets.formula()?,
                module.formula()?,
                thickness.formula()?,
                backlash.formula()?,
            ),
        };
        let edits = each(self.edits, |(name, value)| {
            let edit = match value {
                Edit::Split { plane, positive } => PlannedPart::split(plane.plane(None)?, positive),
                Edit::FilletEach { rounds } => PlannedPart::fillet_each(each(rounds, |(f, r)| {
                    Ok::<_, ModelReadError>((each(f, FilterText::filter)?, r.formula()?))
                })?),
                Edit::VaryingFillet { filter, stops } => PlannedPart::varying_fillet(
                    each(filter, FilterText::filter)?,
                    each(stops, |(s, r)| {
                        Ok::<_, ModelReadError>((s.formula()?, r.formula()?))
                    })?,
                ),
                Edit::UnevenChamfer {
                    filter,
                    reference,
                    on,
                    across,
                } => PlannedPart::uneven_chamfer(
                    each(filter, FilterText::filter)?,
                    reference.face(),
                    on.formula()?,
                    across.formula()?,
                ),
                Edit::RemoveFaces { faces } => {
                    PlannedPart::remove_faces(faces.into_iter().map(|f| f.face()).collect())
                }
                Edit::Raised {
                    text,
                    font,
                    height,
                    depth,
                    plane,
                } => PlannedPart::raised(
                    text,
                    font,
                    height.formula()?,
                    depth.formula()?,
                    plane.plane(None)?,
                ),
                Edit::Engraved {
                    text,
                    font,
                    height,
                    depth,
                    plane,
                } => PlannedPart::engraved(
                    text,
                    font,
                    height.formula()?,
                    depth.formula()?,
                    plane.plane(None)?,
                ),
                Edit::Pierced {
                    text,
                    font,
                    height,
                    plane,
                } => PlannedPart::pierced(text, font, height.formula()?, plane.plane(None)?),
            };
            Ok::<_, ModelReadError>((name.0, edit))
        })?;
        Ok(PlannedPart::wave2e(name, self.name.0, source, edits))
    }
}
