//! Joints with what was added to them, laps, loose pins, and parts in their place.
use std::convert::Infallible;

use feruscad_files::parametric::SolidOp;
use feruscad_files::parametric::freeform_topo::Spot;
use feruscad_files::parametric::joinery::{JointSpec, Output, Side, Spec};
use feruscad_files::parametric::solid_op::{JointChange, LapWall, SolidEdit};
use feruscad_files::parametric::terms::{Distance, Face, Inner, Motion, Turn, Way};
use feruscad_kernel::{Affine, V2};

use super::recorded::*;
use super::*;
use crate::{Lap, Name, Solid};

/// The sizes of a joint. All solids that come out of it share them
#[derive(Clone, Debug)]
pub(crate) struct JointSizes(JointSpec<Recorded>);

impl JointSizes {
    pub(crate) fn new(spec: &Spec<f64>) -> Self {
        let Ok(own) = spec.try_map(|_, _, &size| Ok::<_, Infallible>(given(size)));
        Self(JointSpec(Box::new(own)))
    }

    /// One of the solids that the joint makes
    pub(crate) fn solid(&self, output: Output) -> RecordedOp {
        SolidOp::Joint {
            spec: self.0.clone(),
            output,
            changes: Vec::new(),
        }
    }
}

/// What a joint half gets or loses
#[derive(Clone, Copy, Debug)]
pub(crate) enum JointAction {
    Join,
    Cut,
}

fn placed(by: Affine) -> Record<Motion<Recorded>> {
    let by = Placement::new(by).ok().and_then(rigid::fixed);
    by.map(|by| Motion(Travel::Placed(by))).ok_or(UNCLEAR_TURN)
}

impl Solid {
    /// This solid as what came out of one more change of a joint half
    fn of_half(
        self,
        half: &Self,
        tools: &[&Self],
        change: impl FnOnce(&mut Output, &mut Vec<JointChange<Recorded>>, usize) -> Record<()>,
    ) -> Self {
        let Recipe::Op { op, tools: before } = &**half.recipe() else {
            return self.of_op(Recording::new(Err("missing joint construction")), &[]);
        };
        let changed = op.recipe().and_then(|own| {
            let mut own = own.clone();
            let SolidOp::Joint {
                output, changes, ..
            } = &mut own
            else {
                return Err("missing joint construction");
            };
            change(output, changes, before.len())?;
            Ok(own)
        });
        let added = tools.iter().map(|tool| tool.recipe());
        let tools = before.iter().chain(added).cloned().collect();
        self.with_recipe(Recipe::Op {
            op: Box::new(Recording::new(changed)),
            tools,
        })
    }

    pub(crate) fn of_changed_half(self, half: &Self, action: JointAction, part: &Self) -> Self {
        self.of_half(half, &[part], |_, changes, place| {
            let tool = tool(place);
            changes.push(match action {
                JointAction::Join => JointChange::Join { tool },
                JointAction::Cut => JointChange::Cut { tool },
            });
            Ok(())
        })
    }

    pub(crate) fn of_bent_half(self, half: &Self) -> Self {
        self.of_half(half, &[], |output, _, _| {
            *output = match output {
                Output::First => Output::BentFirst,
                Output::Second => Output::BentSecond,
                _ => return Err("only joint halves can be bent"),
            };
            Ok(())
        })
    }

    pub(crate) fn of_latched_half(self, half: &Self, latch: &JointSizes, place: Affine) -> Self {
        self.of_half(half, &[], |_, changes, _| {
            changes.push(JointChange::Latch {
                spec: latch.0.clone(),
                place: placed(place)?,
            });
            Ok(())
        })
    }

    /// The bodies of a part as one solid where the part is
    pub(crate) fn of_part(self, part: &Name, bodies: &[(&Name, &Self)], place: Affine) -> Self {
        let mut own = bodies.iter().enumerate().map(|(n, (name, _))| {
            let name = (*name).clone();
            let solid = Within::Tool(n);
            Within::Op(Box::new(SolidOp::Steps {
                recipe: terms::Recipe(NamedSolid { name, solid }),
            }))
        });
        let op = own.next().ok_or("a part has no body").and_then(|first| {
            let others: Vec<_> = own.map(Inner).collect();
            let solid = if others.is_empty() {
                first
            } else {
                Within::Op(Box::new(SolidOp::Boolean {
                    base: Inner(first),
                    op: Boolean::Join,
                    tools: others,
                }))
            };
            let name = part.clone();
            let whole = SolidOp::Steps {
                recipe: terms::Recipe(NamedSolid { name, solid }),
            };
            Ok(SolidOp::Edited {
                base: Inner(Within::Op(Box::new(whole))),
                edit: Box::new(SolidEdit::Move { by: placed(place)? }),
            })
        });
        let solids: Vec<_> = bodies.iter().map(|&(_, solid)| solid).collect();
        self.of_op(Recording::new(op), &solids)
    }

    /// A pin that lies in both pieces of a split part, at a place on the seam
    pub(crate) fn of_loose_pin(
        self,
        whole: &Self,
        on: crate::Plane,
        at: V2,
        [diameter, depth]: [Length; 2],
    ) -> Self {
        let pin = SolidEdit::Pin {
            on: recorded::on(on),
            center: Spot {
                x: Distance(Given::Fixed(at.x)),
                y: Distance(Given::Fixed(at.y)),
            },
            diameter: long(diameter),
            depth: long(depth),
        };
        self.of_op(nested(pin), &[whole])
    }
}

/// An edit of the only solid of a step, whose faces keep their names
fn nested(edit: SolidEdit<Recorded>) -> RecordedOp {
    SolidOp::Edited {
        base: tool(0),
        edit: Box::new(edit),
    }
}

/// The piece behind the cut of a lap, and the one in front of it
pub(crate) fn lapped(lap: &Lap) -> [Recording<RecordedOp>; 2] {
    let wall = match &lap.faces.1 {
        FaceOrigin::Named(face) => Ok(LapWall::Named {
            face: Face(FaceOrigin::Named(face.clone())),
        }),
        FaceOrigin::Facing(way, off) => Ok(LapWall::Facing {
            way: Way(*way),
            off: Turn(Given::Fixed(off.in_degrees())),
        }),
        FaceOrigin::Flat | FaceOrigin::Geometric => {
            Err("a lap needs a named wall or a facing direction")
        }
    };
    let back = wall.map(|wall| SolidEdit::Lap {
        side: Side::Back,
        start: on(lap.at),
        end: on(lap.end),
        wall,
        thickness: long(lap.thickness),
        clearance: far(lap.gaps.clearance),
        cut: far(lap.gaps.cut),
        tip: far(lap.gaps.tip),
    });
    let mut front = back.clone();
    if let Ok(SolidEdit::Lap { side, .. }) = &mut front {
        *side = Side::Front;
    }
    [back, front].map(|piece| Recording::new(piece.map(nested)))
}
