//! Preserve the installation, editable handle and service order as one check.
use super::{AssemblyOrder, Check, Draft, Formula, PartFit, PlacedCheck, direction, lower};
use crate::{DriveTool, FastenerInstall, Medium, Part};
use feruscad_files::parametric::{
    AssemblyCheck, DriverInstall, Engagement, Insertion, Key, Parameters, PlannedDriver,
    PlannedHandle, PlannedInsertStep, PlannedProcedure, PlannedScrew, ProcedureStep, ScrewHold,
    ScrewRules, ScrewThread, ScrewTool, SizedScrew,
};

impl Draft {
    pub(super) fn order(&mut self, order: &AssemblyOrder, fits: &[PartFit]) -> PlacedCheck {
        let base = order
            .base()
            .iter()
            .map(|name| self.placed(name))
            .collect::<Result<_, _>>()?;
        let removal = order
            .removal()
            .map(|names| {
                names
                    .map(|name| self.placed(name))
                    .collect::<Result<_, _>>()
            })
            .transpose()?;
        let complete =
            removal.is_some() || order.steps().iter().any(|s| s.installation().is_some());
        let mut steps = Vec::new();
        let mut plain = Vec::new();
        for step in order.steps() {
            let name = step.part_name();
            let part = self.placed(name)?;
            let distance = Formula::fixed(step.distance());
            let insertion = if let Some(install) = step.installation() {
                let handle = if let Some((solid, turn)) = step.handle() {
                    let body =
                        lower::body(solid.recipe(), "handle".parse().unwrap(), &mut self.sizes)
                            .map_err(|_| "cannot capture the handle construction")?;
                    if !body.omissions.is_empty() {
                        return Err("incomplete handle construction");
                    }
                    Some(PlannedHandle {
                        shape: body
                            .part
                            .single_body()
                            .ok_or("unsupported handle construction")?
                            .clone(),
                        turn: Formula::fixed(turn),
                    })
                } else {
                    None
                };
                Insertion::Driven(Box::new(PlannedDriver {
                    install: self.install(install)?,
                    handle,
                }))
            } else {
                let approach = direction(step.approach_direction());
                if !complete {
                    plain.push(PlannedInsertStep {
                        part,
                        distance,
                        approach,
                    });
                    continue;
                }
                Insertion::Slide {
                    way: approach,
                    pressed: Vec::new(),
                }
            };
            steps.push(ProcedureStep {
                part,
                distance,
                insertion,
            });
        }
        let mut procedure = PlannedProcedure {
            base,
            steps,
            removal,
        };
        for fit in fits.iter().filter(|fit| fit.is_press()) {
            let [a, b] = fit.parts();
            if !order.names().any(|n| n == a) || !order.names().any(|n| n == b) {
                continue;
            }
            if !complete {
                if !order.base().contains(a) || !order.base().contains(b) {
                    return Err("insertion allows a press fit");
                }
                continue;
            }
            procedure.press(&[self.placed(a)?, self.placed(b)?])?;
        }
        if !complete {
            return Ok(Check::AssemblyOrder {
                base: procedure.base,
                steps: plain,
            });
        }
        Ok(AssemblyCheck::Procedure(Box::new(procedure)).into())
    }

    pub(super) fn fastener(&self, install: &FastenerInstall, parts: &[Part]) -> PlacedCheck {
        let mut plan = self.install(install)?.standalone();
        // The named parts include both the stack and explicit exclusions.
        for part in parts {
            if !install.names().any(|name| name == part.name()) {
                plan.around.push(self.placed(part.name())?);
            }
        }
        Ok(AssemblyCheck::Fastener(Box::new(plan)).into())
    }

    fn install(&self, install: &FastenerInstall) -> Result<DriverInstall, &'static str> {
        let stack = install.stack().iter().map(|name| self.placed(name));
        Ok(install.planned(stack.collect::<Result<_, _>>()?))
    }
}

impl FastenerInstall {
    /// The screw with its limits as numbers, wherever its parts are
    pub(crate) fn sized(&self) -> Result<SizedScrew, String> {
        SizedScrew::of(
            &self.planned(Vec::new()).standalone(),
            &Parameters::default(),
        )
    }

    fn planned(&self, stack: Vec<Key>) -> DriverInstall {
        let screw = self.fastener();
        let (at, into, medium, rules) = self.specification();
        DriverInstall {
            screw: PlannedScrew {
                kind: screw.kind().into(),
                size: screw.size().into(),
                length: Formula::fixed(screw.length()),
                thread: ScrewThread::Length(Formula::fixed(screw.thread_length())),
            },
            at: [at.x, at.y, at.z].map(Formula::fixed),
            into: direction(into),
            stack,
            engagement: Engagement::Clear(match medium {
                Medium::Plastic => ScrewHold::Plastic,
                Medium::Metal => ScrewHold::Metal,
                Medium::Wood => ScrewHold::Wood,
                Medium::Anchor { hole, depth } => ScrewHold::Anchor {
                    hole: Formula::fixed(*hole),
                    depth: Formula::fixed(*depth),
                },
                Medium::HeatSetInsert { grip, .. } => ScrewHold::Insert {
                    grip: Formula::fixed(*grip),
                },
                Medium::Nut { grip, .. } => ScrewHold::Nut {
                    grip: Formula::fixed(*grip),
                },
            }),
            rules: ScrewRules {
                thread: rules.engagement.map(Formula::fixed),
                wall: rules.wall.map(Formula::fixed),
                tip_room: rules.tip_room.map(Formula::fixed),
                access: Some(Formula::fixed(rules.access)),
                may_stand_out: rules.may_stand_out,
                tool: rules.tool.map(|tool| match tool {
                    DriveTool::HexKey => ScrewTool::HexKey,
                    DriveTool::Socket => ScrewTool::Socket,
                    DriveTool::Round(d) => ScrewTool::Round(Formula::fixed(d)),
                }),
            },
        }
    }
}
