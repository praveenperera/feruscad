//! Preserve the installation, editable handle and service order as one check.
use super::{AssemblyOrder, Check, Draft, Formula, PartFit, PlacedCheck, direction, lower};
use crate::{DriveTool, FastenerInstall, FastenerKind, Medium, MetricSize};
use feruscad_files::parametric::{
    AssemblyCheck, Insertion, PlannedDriver, PlannedHandle, PlannedInsertStep, PlannedInstall,
    PlannedProcedure, PlannedScrew, ProcedureStep, ScrewHold, ScrewKind, ScrewRules, ScrewSize,
    ScrewThread, ScrewTool,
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
        for (i, step) in order.steps().iter().enumerate() {
            let name = step.part_name();
            let part = self.placed(name)?;
            let distance = Formula::fixed(step.distance());
            let pressed = |other| {
                fits.iter().any(|fit| {
                    fit.is_press() && fit.parts().contains(&name) && fit.parts().contains(&other)
                })
            };
            let mut contacts = order
                .names()
                .take(order.base().len() + i)
                .filter(|p| pressed(*p));
            let insertion = if let Some(install) = step.installation() {
                let threaded = if let Some(owner) = contacts.next() {
                    if install.thread_owner().ok() != Some(owner) || contacts.next().is_some() {
                        return Err("only the thread owner can engage the screw");
                    }
                    true
                } else {
                    false
                };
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
                    threaded,
                    handle,
                }))
            } else {
                if contacts.next().is_some() {
                    return Err("insertion allows a press fit");
                }
                let approach = direction(step.approach_direction());
                if !complete {
                    plain.push(PlannedInsertStep {
                        part,
                        distance,
                        approach,
                    });
                    continue;
                }
                Insertion::Slide(approach)
            };
            steps.push(ProcedureStep {
                part,
                distance,
                insertion,
            });
        }
        if !complete {
            return Ok(Check::AssemblyOrder { base, steps: plain });
        }
        Ok(AssemblyCheck::Procedure(Box::new(PlannedProcedure {
            base,
            steps,
            removal,
        }))
        .into())
    }

    fn install(&self, install: &FastenerInstall) -> Result<PlannedInstall, &'static str> {
        let screw = install.fastener();
        let (at, into, medium, rules) = install.specification();
        let kind = match screw.kind() {
            FastenerKind::SocketHeadCap => ScrewKind::SocketHeadCap,
            FastenerKind::ButtonHead => ScrewKind::ButtonHead,
            FastenerKind::Countersunk => ScrewKind::Countersunk,
            FastenerKind::HexBolt => ScrewKind::HexBolt,
        };
        let size = match screw.size() {
            MetricSize::M2 => ScrewSize::M2,
            MetricSize::M2_5 => ScrewSize::M2_5,
            MetricSize::M3 => ScrewSize::M3,
            MetricSize::M4 => ScrewSize::M4,
            MetricSize::M5 => ScrewSize::M5,
            MetricSize::M6 => ScrewSize::M6,
            MetricSize::M8 => ScrewSize::M8,
            MetricSize::M10 => ScrewSize::M10,
        };
        Ok(PlannedInstall {
            screw: PlannedScrew {
                kind,
                size,
                length: Formula::fixed(screw.length()),
                thread: ScrewThread::Length(Formula::fixed(screw.thread_length())),
            },
            at: [at.x, at.y, at.z].map(Formula::fixed),
            into: direction(into),
            stack: install
                .stack()
                .iter()
                .map(|name| self.placed(name))
                .collect::<Result<_, _>>()?,
            around: Vec::new(),
            hold: match medium {
                Medium::Plastic => ScrewHold::Plastic,
                Medium::Metal => ScrewHold::Metal,
                Medium::HeatSetInsert { grip, .. } => ScrewHold::Insert {
                    grip: Formula::fixed(*grip),
                },
                Medium::Nut { grip, .. } => ScrewHold::Nut {
                    grip: Formula::fixed(*grip),
                },
            },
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
        })
    }
}
