use super::*;
use crate::{Angle, LapGaps, Name, Solid};
use feruscad_files::parametric::joinery::{Change, Joinery, Output, Side, Spec, Wall};
use feruscad_kernel::{Affine, V2};
use feruscad_units::Dimension;

#[derive(Debug)]
pub(crate) struct LapRecipe {
    pub at: Plane,
    pub end: Plane,
    pub faces: FaceOrigin,
    pub thickness: Length,
    pub gaps: LapGaps,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum JointAction {
    Join,
    Cut,
}

#[derive(Debug)]
pub(crate) enum JoineryRecipe {
    Part {
        part: Name,
        bodies: Vec<Name>,
        place: Affine,
    },
    Pin {
        on: Plane,
        at: V2,
        diameter: Length,
        depth: Length,
    },
    Lap(Arc<LapRecipe>, Side),
    Joint(Arc<Spec<f64>>, Output),
    Change(JointAction),
    Bend,
    Latch(Placement, Arc<Spec<f64>>),
}

impl Solid {
    pub(crate) fn joinery(self, source: JoineryRecipe, tools: &[&Solid]) -> Self {
        self.wave(crate::parametric::Wave::Joinery(source), tools)
    }
    pub(crate) fn joint_output(self, spec: &Arc<Spec<f64>>, output: Output) -> Self {
        self.joinery(JoineryRecipe::Joint(spec.clone(), output), &[])
    }
}

impl Plan<'_> {
    pub(super) fn joinery(&mut self, root: &Recipe, name: &Key) -> Result<Joinery> {
        if !root.has_joinery() {
            return Ok(Joinery::Stock(Box::new(self.operand(root, name)?)));
        }
        match root {
            Recipe::Wave { source, tools } => {
                let crate::parametric::Wave::Joinery(source) = &**source else {
                    return Err(Error::unsupported(
                        "this kernel operation cannot take a joint as input",
                    ));
                };
                self.joint_source(source, tools, name)
            }
            Recipe::Shift { base, .. }
            | Recipe::Turn { base, .. }
            | Recipe::Placed { base, .. } => {
                let Work::Move(by) = self.work(root, &Names::default())? else {
                    unreachable!()
                };
                Ok(Joinery::Move {
                    stock: Box::new(self.joinery(base, name)?),
                    by,
                })
            }
            Recipe::Boolean { base, op, tools } => {
                let mut body = self.joinery(base, name)?;
                for tool in tools {
                    body = Joinery::Boolean {
                        base: Box::new(body),
                        op: *op,
                        tool: Box::new(self.joinery(tool, name)?),
                    };
                }
                Ok(body)
            }
            _ => Err(Error::unsupported(
                "this feature cannot be applied to a joint body",
            )),
        }
    }

    fn joint_source(
        &mut self,
        source: &JoineryRecipe,
        tools: &[Arc<Recipe>],
        name: &Key,
    ) -> Result<Joinery> {
        let fixed = |place| rigid::fixed(place).ok_or_else(unclear_turn);
        let plane = |p: &Plane, sizes: &mut Dimensions| {
            shapes::section_plane(p, None, [Formula::mm(0.), Formula::mm(0.)], sizes)
        };
        Ok(match source {
            JoineryRecipe::Part {
                part,
                bodies,
                place,
            } => {
                let place = Placement::new(*place).map_err(|_| unclear_turn())?;
                let bodies = bodies
                    .iter()
                    .zip(tools)
                    .map(|(body, tool)| {
                        let key = feature_key(body.as_str())?;
                        Ok((key.clone(), self.joinery(tool, &key)?))
                    })
                    .collect::<Result<_>>()?;
                Joinery::Part {
                    name: feature_key(part.as_str())?,
                    bodies,
                    place: fixed(place)?,
                }
            }
            JoineryRecipe::Pin {
                on,
                at,
                diameter,
                depth,
            } => Joinery::Pin {
                stock: Box::new(self.joinery(&tools[0], name)?),
                on: plane(on, self.sizes),
                at: [at.x, at.y].map(Formula::mm),
                diameter: self.sizes.size(source, "diameter", &Dim::fixed(*diameter)),
                depth: self.sizes.size(source, "depth", &Dim::fixed(*depth)),
            },
            JoineryRecipe::Lap(lap, side) => {
                let mut names = Names::default();
                let stock = Box::new(if tools[0].has_joinery() {
                    self.joinery(&tools[0], name)?
                } else {
                    Joinery::Stock(Box::new(self.named_operand(&tools[0], name, &mut names)?))
                });
                let wall = match &lap.faces {
                    FaceOrigin::Named(face) => Wall::Named(names.face(face)?),
                    FaceOrigin::Facing(way, off) => {
                        Wall::Facing(direction(*way), Formula::degrees(off.in_degrees()))
                    }
                    _ => {
                        return Err(Error::unsupported(
                            "a lap needs a named wall or a facing direction",
                        ));
                    }
                };
                let at = plane(&lap.at, self.sizes);
                let end = plane(&lap.end, self.sizes);
                let mut mm = |key, size| self.sizes.size(&**lap, key, &Dim::fixed(size));
                Joinery::Lap {
                    stock,
                    side: *side,
                    at,
                    end,
                    wall,
                    thickness: mm("thickness", lap.thickness),
                    clearance: mm("clearance", lap.gaps.clearance),
                    cut: mm("cut", lap.gaps.cut),
                    tip: mm("tip", lap.gaps.tip),
                }
            }
            JoineryRecipe::Joint(spec, output) => {
                let planned = spec.try_map(|label, unit, &value| {
                    Ok::<_, Error>(if unit == Dimension::ANGLE {
                        self.sizes
                            .size(&**spec, label, &Dim::fixed(Angle::degrees(value)))
                    } else {
                        self.sizes
                            .size(&**spec, label, &Dim::fixed(Length::mm(value)))
                    })
                })?;
                Joinery::Joint {
                    spec: Box::new(planned),
                    output: *output,
                    changes: Vec::new(),
                }
            }
            JoineryRecipe::Bend | JoineryRecipe::Change(_) | JoineryRecipe::Latch(..) => {
                let mut body = self.joinery(&tools[0], name)?;
                let Joinery::Joint {
                    output, changes, ..
                } = &mut body
                else {
                    return Err(Error::unsupported("missing joint construction"));
                };
                match source {
                    JoineryRecipe::Bend => {
                        *output = match output {
                            Output::First => Output::BentFirst,
                            Output::Second => Output::BentSecond,
                            _ => return Err(Error::unsupported("only joint halves can be bent")),
                        }
                    }
                    JoineryRecipe::Change(action) => {
                        let tool = self.joinery(&tools[1], name)?;
                        changes.push(match action {
                            JointAction::Join => Change::Join(tool),
                            JointAction::Cut => Change::Cut(tool),
                        });
                    }
                    JoineryRecipe::Latch(place, expected) => {
                        if !matches!(&*tools[1],Recipe::Wave {source,..} if matches!(&**source,crate::parametric::Wave::Joinery(JoineryRecipe::Joint(spec,Output::Arm)) if Arc::ptr_eq(spec,expected)))
                        {
                            return Err(Error::unsupported("the snap latch arm was replaced"));
                        }
                        let Joinery::Joint {
                            spec,
                            output: Output::Arm,
                            ..
                        } = self.joinery(&tools[1], name)?
                        else {
                            return Err(Error::unsupported(
                                "the latch arm has no snap latch construction",
                            ));
                        };
                        changes.push(Change::Latch {
                            spec,
                            place: fixed(*place)?,
                        });
                    }
                    _ => unreachable!(),
                }
                body
            }
        })
    }
}
