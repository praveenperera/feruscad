//! Advanced features whose selectors and dimensions must survive a rebuild.
use super::{Node, sketch::plane_parts, solid::FeatureNames};
use feruscad_files::parametric::{
    Formula, Key, PlannedAdvancedOp as Op, PlannedAdvancedShape as Shape, PlannedDirection,
    PlannedEdgeFilter as Filter, PlannedPlane,
};
use feruscad_kernel::FaceName;

impl Node {
    pub(super) fn length_or(&self, index: usize, default: Formula) -> Option<Formula> {
        match self.arg(index) {
            None => Some(default),
            Some(value) => value.length(),
        }
    }

    pub(super) fn sweep_up(&self, frame: usize) -> Option<Option<PlannedDirection>> {
        for (i, default) in [
            (frame, "Steady"),
            (frame + 2, "None"),
            (frame + 3, "Same"),
            (frame + 4, "Solid"),
        ] {
            if self
                .arg(i)
                .is_some_and(|v| v.call() != default || v.extra(0))
            {
                return None;
            }
        }
        if self.extra(frame + 5) {
            return None;
        }
        Some(match self.arg(frame + 1) {
            Some(up) => Some(up.direction()?),
            None => None,
        })
    }

    pub(super) fn advanced_shape(&self) -> Option<Shape> {
        Some(match self.call() {
            "sweep" => Shape::Sweep {
                on: PlannedPlane::xy(),
                sketch: self.arg(0)?.profile_sketch()?,
                path: self.arg(1)?.wire()?,
                up: self.sweep_up(2)?,
            },
            "sweep_between" => Shape::SweepBetween {
                stops: self
                    .arg(0)?
                    .items()?
                    .iter()
                    .map(|stop| {
                        if stop.call() != "drawing_at" || stop.extra(2) {
                            return None;
                        }
                        Some((stop.arg(0)?.scalar()?, stop.arg(1)?.profile_sketch()?))
                    })
                    .collect::<Option<_>>()?,
                path: self.arg(1)?.wire()?,
                straight: match self.arg(2) {
                    None => false,
                    Some(change) if change.call() == "Straight" => true,
                    Some(change)
                        if change.call() == "Smooth"
                            && super::sketch::is_zero(
                                &(change.arg(0)?.length()?
                                    - Formula::mm(feruscad_kernel::LOFT_BULGE)),
                            ) =>
                    {
                        false
                    }
                    _ => return None,
                },
                up: self.sweep_up(3)?,
            },
            "extrude_beveled" | "beveled_extrude" if !self.extra(4) => Shape::BeveledExtrude {
                on: match self.arg(3) {
                    Some(p) => p.plane()?,
                    None => PlannedPlane::xy(),
                },
                sketch: self.arg(0)?.profile_sketch()?,
                height: self.arg(1)?.length()?,
                bevel: self.arg(2)?.length()?,
            },
            "thread_ridge" if !self.extra(8) => {
                if self.arg(6).is_some_and(|hand| hand.call() != "Right")
                    || self.arg(7).is_some_and(|v| v.truth() != Some(false))
                {
                    return None;
                }
                let pitch = self.arg(1)?.length()?;
                let depth = self.length_or(3, pitch.clone() * 0.6)?;
                let crest = self.length_or(5, Formula::mm(0.))?;
                // The kernel's default 0.42 pitch is measured at the foot,
                // 0.3 mm below the wall. Explicit widths are at the wall.
                let half_width = match self.arg(4) {
                    Some(width) => width.length()?,
                    None => {
                        let root = Formula::mm(0.3);
                        (pitch.clone() * 0.42 * depth.clone() + crest.clone() * root.clone())
                            / (depth.clone() + root)
                    }
                };
                Shape::ThreadRidge {
                    radius: self.arg(0)?.length()?,
                    pitch,
                    height: self.arg(2)?.length()?,
                    depth,
                    half_width,
                    crest,
                }
            }
            _ => return None,
        })
    }

    pub(super) fn cap_direction(&self) -> Option<bool> {
        use feruscad_files::parametric::CardinalAxis::*;
        if self.call() != "facing" || self.extra(2) {
            return None;
        }
        let mut faces = self.arg(0)?;
        if faces.call() == "flat" && !faces.extra(1) {
            faces = faces.arg(0)?;
        }
        if faces.call() != "faces" || faces.extra(0) {
            return None;
        }
        match self.arg(1)?.direction()? {
            PlannedDirection::Cardinal(PosZ) => Some(true),
            PlannedDirection::Cardinal(NegZ) => Some(false),
            _ => None,
        }
    }

    fn rim(&self) -> Option<Vec<Filter>> {
        let edges = self.arg(1)?;
        if edges.call() != "beside"
            || edges.extra(2)
            || edges.arg(0)?.call() != "edges"
            || edges.arg(0)?.extra(0)
        {
            return None;
        }
        let faces = edges.arg(1)?;
        let stock = self.arg(0)?;
        if stock.call() == "common"
            && stock.arg(0)?.call() == "extrude"
            && stock.arg(0)?.arg(0)?.call() == "rounded_rectangle"
            && stock.arg(1)?.call() == "sphere"
            && faces.call() == "sphere"
            && !faces.extra(1)
            && faces.arg(0)?.call() == "faces"
            && !faces.arg(0)?.extra(0)
        {
            return Some(vec![Filter::Curved]);
        }
        let top = faces.cap_direction()?;
        let mut base = stock;
        if stock.call() == "fillet"
            && !stock.extra(3)
            && matches!(
                stock.arg(1)?.edge_filters()?.as_slice(),
                [Filter::Along(PlannedDirection::Cardinal(
                    feruscad_files::parametric::CardinalAxis::PosZ
                ))]
            )
        {
            base = stock.arg(0)?;
            if base.call() != "box" {
                return None;
            }
        }
        let point = match base.call() {
            "box" if stock.call() == "fillet" => {
                let [x, y, z] = base.arg(3)?.coords()?;
                [
                    x,
                    y - base.arg(1)?.length()? / 2.,
                    z + base.arg(2)?.length()? * if top { 0.5 } else { -0.5 },
                ]
            }
            "cylinder" => {
                let [x, y, z] = base.arg(2)?.coords()?;
                [
                    x + base.arg(0)?.length()?,
                    y,
                    if top { z + base.arg(1)?.length()? } else { z },
                ]
            }
            _ => return None,
        };
        Some(vec![Filter::At(point)])
    }

    pub(super) fn edge_filters(&self) -> Option<Vec<Filter>> {
        let mut node = self;
        let mut filters = Vec::new();
        while node.call() != "edges" {
            filters.push(match node.call() {
                "concave" if !node.extra(1) => Filter::Concave,
                "convex" if !node.extra(1) => Filter::Convex,
                "straight" if !node.extra(1) => Filter::Straight,
                "curved" if !node.extra(1) => Filter::Curved,
                "along" if !node.extra(2) => Filter::Along(node.arg(1)?.direction()?),
                "at" if !node.extra(2) => Filter::At(node.arg(1)?.coords()?),
                _ => return None,
            });
            node = node.arg(0)?;
        }
        filters.reverse();
        (!node.extra(0)).then_some(filters)
    }

    pub(super) fn selected_faces(&self, first: &Key) -> Option<Vec<FaceName>> {
        let stock = self.arg(0)?;
        let choice = self.arg(
            if matches!(self.call(), "chamfer_from" | "uneven_chamfer") {
                2
            } else {
                1
            },
        )?;
        match choice.call() {
            // A box has one stable face in each cardinal direction. Never
            // substitute these names after a move or a topology change.
            "facing" if !choice.extra(2) => {
                use feruscad_files::parametric::CardinalAxis::*;
                let mut finder = choice.arg(0)?;
                if finder.call() == "flat" && !finder.extra(1) {
                    finder = finder.arg(0)?;
                }
                if finder.call() != "faces" || finder.extra(0) {
                    return None;
                }
                let base = if stock.call() == "named" {
                    stock.arg(0)?
                } else {
                    stock
                };
                if base.call() != "box" {
                    return None;
                }
                let PlannedDirection::Cardinal(direction) = choice.arg(1)?.direction()? else {
                    return None;
                };
                let name = FaceName::feature(first.as_str());
                Some(vec![match direction {
                    PosZ => name.end(),
                    NegZ => name.start(),
                    NegY => name.side(0, 4),
                    PosX => name.side(1, 4),
                    PosY => name.side(2, 4),
                    NegX => name.side(3, 4),
                }])
            }
            "named_face" | "named_faces"
                if choice.arg(0)?.site() == stock.site() && !choice.extra(2) =>
            {
                Some(vec![choice.arg(1)?.face(stock)?])
            }
            "named"
                if choice.arg(0)?.call() == "faces"
                    && !choice.arg(0)?.extra(0)
                    && !choice.extra(2) =>
            {
                Some(vec![choice.arg(1)?.face(stock)?])
            }
            _ => None,
        }
    }

    pub(super) fn advanced_op(
        &self,
        first: &Key,
        tool: &Node,
        name: Key,
        names: &mut FeatureNames,
    ) -> Option<Op> {
        let size = || self.arg(2)?.length();
        Some(match self.call() {
            "blend" if self.arg(3).is_none() && !self.extra(5) => {
                let radius = size()?;
                Op::Blend {
                    other: Box::new(tool.operand(name, names)?),
                    cell: self.length_or(4, radius.clone() / 10.)?,
                    radius,
                }
            }
            "shell_around" if !self.extra(3) => {
                let choice = self.arg(1)?;
                let open_flat = choice.call() == "flat"
                    && !choice.extra(1)
                    && choice.arg(0)?.call() == "faces"
                    && !choice.arg(0)?.extra(0);
                Op::ShellAround {
                    wall: size()?,
                    open_flat,
                    open_faces: if open_flat {
                        vec![]
                    } else {
                        self.selected_faces(first)?
                    },
                }
            }
            "thicken" if !self.extra(3) => Op::Thicken {
                faces: self.selected_faces(first)?,
                thickness: size()?,
            },
            "draft" if !self.extra(4) => Op::Draft {
                faces: self.selected_faces(first)?,
                angle: self.arg(2)?.scalar()?,
                neutral: self.arg(3)?.plane()?,
            },
            "stretch" | "stretched" if !self.extra(3) => {
                let ([x, y, z], axis, _) = plane_parts(self.arg(1)?.plane()?);
                // Project the plane origin onto its unit normal.
                let [a, b, c] = match &axis {
                    PlannedDirection::Cardinal(d) => {
                        super::axis_step(*d, Formula::mm(1.)).map(|v| v / Formula::mm(1.))
                    }
                    PlannedDirection::Vector([a, b, c]) => {
                        let norm =
                            (a.clone().squared() + b.clone().squared() + c.clone().squared())
                                .sqrt();
                        [
                            a.clone() / norm.clone(),
                            b.clone() / norm.clone(),
                            c.clone() / norm,
                        ]
                    }
                };
                Op::Stretch {
                    axis,
                    at: x * a + y * b + z * c,
                    delta: size()?,
                }
            }
            "move_faces" if !self.extra(4) => Op::MoveFaces {
                faces: self.selected_faces(first)?,
                distance: size()?,
                others: self.length_or(3, Formula::mm(0.))?,
            },
            "push_faces" if !self.extra(3) => Op::PushFaces {
                faces: self.selected_faces(first)?,
                distance: size()?,
            },
            "fillet" | "round" if !self.extra(3) => Op::RoundFiltered {
                filter: self.arg(1)?.edge_filters().or_else(|| self.rim())?,
                radius: size()?,
            },
            "chamfer" if !self.extra(3) => Op::ChamferFiltered {
                filter: self.arg(1)?.edge_filters().or_else(|| self.rim())?,
                size: size()?,
            },
            _ => return None,
        })
    }
}
