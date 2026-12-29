//! Inspect the authored plan before extrusion lowering. A failed stage must
//! not hide later operations, secondary sections or nested tool histories.
use super::{Origin, Transfer, omitted};
use feruscad_files::parametric::{
    Depth, FirstWork, Key, Operand, Origin as Source, PatternLayout, PatternOp,
    PlannedAdvancedOp as AdvancedOp, PlannedAdvancedShape as AdvancedShape, PlannedBody,
    PlannedDrillHead, PlannedEdgeFilter, PlannedLoop, PlannedMechanical, PlannedPart,
    PlannedProfile2d as Profile, PlannedShape as Shape, PlannedShapeOp as Op, PlannedSketch,
    PlannedTransform, Work,
};

pub(crate) fn history_losses(part: &PlannedPart) -> Vec<Transfer> {
    let mut losses = Vec::new();
    for body in part.bodies() {
        construction(body, &mut losses);
    }
    losses
}

fn construction(body: &PlannedBody, losses: &mut Vec<Transfer>) {
    let first = &body.first;
    let mut feature = Feature {
        key: &first.name,
        origin: first.origin().into(),
        losses,
    };
    match &first.work {
        FirstWork::Shape(shape) => feature.shape(shape, "shape"),
        FirstWork::Mechanical(tool) => feature.mechanical(tool, "mechanical"),
        FirstWork::Pad { sketch, .. } => feature.sketch(sketch),
        FirstWork::Imported(_) => {}
    }
    for step in &body.then {
        let mut feature = Feature {
            key: &step.name,
            origin: Source::from(step.origin).into(),
            losses,
        };
        match &step.work {
            Work::Pattern(pattern) => {
                let layout = match *pattern.layout {
                    PatternLayout::Linear { .. } => "linear_pattern",
                    PatternLayout::Grid { .. } => "grid_pattern",
                    PatternLayout::Circular { .. } => "circular_pattern",
                };
                feature.kind("pattern", layout);
                match &pattern.op {
                    PatternOp::Body => {}
                    PatternOp::Cut(tool) | PatternOp::Join(tool) => feature.tool(tool),
                }
            }
            Work::Boolean { tool, .. } => feature.tool(tool),
            Work::Move(PlannedTransform::ShapeOp(op)) => feature.operation(op),
            Work::Pocket { sketch, depth, .. } => {
                feature.sketch(sketch);
                if let Depth::Drill { head, .. } = depth {
                    match head {
                        PlannedDrillHead::Counterbore { .. } => feature.loss("history", "counterbore", "A plain pocket cannot retain the counterbore radius and shoulder depth"),
                        PlannedDrillHead::Countersink { .. } => feature.loss("history", "countersink", "A plain pocket cannot retain the countersink radius and cone angle"),
                        PlannedDrillHead::Plain => {}
                    }
                }
            }
            Work::Pad { sketch, .. } => feature.sketch(sketch),
            Work::Move(_) | Work::Round { .. } | Work::Chamfer { .. } => {}
        }
    }
}

struct Feature<'a> {
    key: &'a Key,
    origin: Origin,
    losses: &'a mut Vec<Transfer>,
}

impl Feature<'_> {
    fn loss(&mut self, property: &'static str, reason: &'static str, detail: &str) {
        self.losses.push(Transfer {
            origin: self.origin,
            ..omitted(self.key, property, reason).detail(detail)
        });
    }

    // Keep the category codes consumed by existing clients alongside the
    // precise operation, even when several operations share one feature key.
    fn kind(&mut self, category: &'static str, kind: &'static str) {
        let detail = format!(
            "The {} parameters and dependencies are fixed in the boundary",
            kind.replace('_', " ")
        );
        self.loss("history", category, &detail);
        self.loss("operation", kind, &detail);
    }

    fn tool(&mut self, tool: &Operand) {
        match tool {
            Operand::Shape(shape) => self.shape(shape, "shape_operand"),
            Operand::Mechanical(tool) => self.mechanical(tool, "mechanical_operand"),
            Operand::Construction(body) => construction(body, self.losses),
            Operand::Prism { sketch, .. } => self.sketch(sketch),
        }
    }

    fn sketch(&mut self, sketch: &PlannedSketch) {
        for outline in std::iter::once(sketch.outline()).chain(sketch.holes()) {
            if let PlannedLoop::Profile2d(profile) = outline {
                self.loss(
                    "profile",
                    "computed_profile_2d",
                    "The computed 2D profile requires a fixed boundary",
                );
                self.profile(profile);
            }
        }
    }

    fn profile(&mut self, profile: &Profile) {
        let kind = match profile {
            Profile::Ellipse { .. } => "ellipse",
            Profile::Path { .. } => "path",
            Profile::Slot { .. } => "slot",
            Profile::RegularPolygon { .. } => "regular_polygon",
            Profile::Boolean { left, right, .. } => {
                self.profile(left);
                self.profile(right);
                "profile_boolean"
            }
            Profile::Offset { base, .. } => {
                self.profile(base);
                "profile_offset"
            }
            Profile::Loop(outline) => {
                if let PlannedLoop::Profile2d(inner) = &**outline {
                    self.profile(inner);
                }
                "profile_loop"
            }
        };
        self.loss(
            "profile",
            kind,
            &format!(
                "The {} sketch dimensions cannot be edited",
                kind.replace('_', " ")
            ),
        );
    }

    fn mechanical(&mut self, tool: &PlannedMechanical, category: &'static str) {
        use PlannedMechanical::*;
        self.kind(
            category,
            match tool {
                ThreadedRod { .. } => "threaded_rod",
                ThreadCutter { .. } => "thread_cutter",
                ExternalGear { .. } => "external_gear",
                InternalGear { .. } => "internal_gear",
                Spring { .. } => "spring",
            },
        );
    }

    fn shape(&mut self, shape: &Shape, category: &'static str) {
        let kind = match shape {
            Shape::Cone { .. } => "cone",
            Shape::Sphere { .. } => "sphere",
            Shape::Torus { .. } => "torus",
            Shape::Pipe { .. } => "pipe",
            Shape::Revolve { sketch, .. } => {
                self.sketch(sketch);
                "revolve"
            }
            Shape::Loft { sections } => {
                for section in sections {
                    self.sketch(&section.sketch);
                }
                "loft"
            }
            Shape::Hull(tools) => {
                for tool in tools {
                    self.tool(tool);
                }
                "hull"
            }
            Shape::Advanced(advanced) => match &**advanced {
                AdvancedShape::Sweep { sketch, .. } => {
                    self.sketch(sketch);
                    "sweep"
                }
                AdvancedShape::SweepBetween { stops, .. } => {
                    for (_, sketch) in stops {
                        self.sketch(sketch);
                    }
                    "sweep_between"
                }
                AdvancedShape::BeveledExtrude { sketch, .. } => {
                    self.sketch(sketch);
                    "beveled_extrude"
                }
                AdvancedShape::ThreadRidge { .. } => "thread_ridge",
            },
        };
        self.kind(category, kind);
    }

    fn operation(&mut self, op: &Op) {
        let kind = match op {
            Op::Mirror(_) => "mirror",
            Op::Resize { .. } => "resize",
            Op::Shell { .. } => "shell",
            Op::Hollow { .. } => "hollow",
            Op::Offset { .. } => "offset",
            Op::Advanced(advanced) => match &**advanced {
                AdvancedOp::Blend { other, .. } => {
                    self.tool(other);
                    "blend"
                }
                AdvancedOp::ShellAround { .. } => "shell_around",
                AdvancedOp::Thicken { .. } => "thicken",
                AdvancedOp::Draft { .. } => "draft",
                AdvancedOp::Stretch { .. } => "stretch",
                AdvancedOp::MoveFaces { .. } => "move_faces",
                AdvancedOp::PushFaces { .. } => "push_faces",
                AdvancedOp::RoundFiltered { filter, .. } => {
                    self.filters(filter);
                    "round_filtered"
                }
                AdvancedOp::ChamferFiltered { filter, .. } => {
                    self.filters(filter);
                    "chamfer_filtered"
                }
            },
        };
        self.kind("shape_operation", kind);
    }

    fn filters(&mut self, filters: &[PlannedEdgeFilter]) {
        use PlannedEdgeFilter::*;
        for filter in filters {
            let kind = match filter {
                Concave => "concave",
                Convex => "convex",
                Straight => "straight",
                Curved => "curved",
                Along(_) => "along",
                At(_) => "at",
            };
            self.loss(
                "edge_filter",
                kind,
                &format!("The {kind} edge selection cannot be re-evaluated after edits"),
            );
        }
    }
}
