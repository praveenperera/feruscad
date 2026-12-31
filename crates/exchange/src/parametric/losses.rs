//! Inspect the authored plan before extrusion lowering. A failed stage must
//! not hide later operations, secondary sections or nested tool histories.
use super::{Origin, ParametricTarget, Transfer, omitted};
use feruscad_files::parametric::{
    Depth, FirstWork, Formula, Key, Operand, Origin as Source, PatternLayout, PatternOp,
    PlannedAdvancedOp as AdvancedOp, PlannedAdvancedShape as AdvancedShape, PlannedBody,
    PlannedDrillHead, PlannedEdgeFilter, PlannedGear, PlannedGearKind, PlannedLoop,
    PlannedMechanical, PlannedPart, PlannedProfile2d as Profile, PlannedShape as Shape,
    PlannedShapeOp as Op, PlannedSketch, PlannedSurface, PlannedTooth, PlannedTrainMember,
    PlannedTransform, SurfaceSolid, Work, WormMember,
};
use feruscad_kernel::GivesWay;

pub(crate) fn history_losses(part: &PlannedPart, target: ParametricTarget) -> Vec<Transfer> {
    let mut losses = Vec::new();
    for body in part.bodies() {
        construction(body, target, &mut losses);
    }
    wave_construction(part, target, &mut losses);
    losses
}

// The kernel recipe types expose public views through PlannedPart.
fn wave_construction(part: &PlannedPart, target: ParametricTarget, losses: &mut Vec<Transfer>) {
    let Some(body) = part.wave2e_body() else {
        return;
    };
    let mut first = Feature {
        key: &body.name,
        origin: Origin::Authored,
        target,
        losses,
    };
    let shape = &body.first;
    let kind = if let Some((operand,)) = shape.as_stock() {
        first.tool(operand);
        "stock"
    } else if let Some((_, _, profile)) = shape.as_rounded_pipe() {
        first.sketch(profile);
        "rounded_pipe"
    } else if let Some((_, sketch, target, _)) = shape.as_extrude_to() {
        first.sketch(sketch);
        first.tool(target);
        "extrude_to"
    } else if let Some((left, right)) = shape.as_minkowski() {
        first.tool(left);
        first.tool(right);
        "minkowski"
    } else if shape.as_bar().is_some() {
        "bar"
    } else if shape.as_frame().is_some() {
        "frame"
    } else if let Some((sketch, _)) = shape.as_roof() {
        first.sketch(sketch);
        "roof"
    } else if shape.as_gear_drive().is_some() {
        "gear_drive"
    } else if shape.as_step_drive().is_some() {
        "step_drive"
    } else if shape.as_planetary_gears().is_some() {
        "planetary_gears"
    } else if shape.as_polyhedron().is_some() {
        "polyhedron"
    } else if shape.as_point_hull().is_some() {
        "point_hull"
    } else if shape.as_relief().is_some() {
        "relief"
    } else if let Some((left, right, ..)) = shape.as_voxel_join() {
        first.tool(left);
        first.tool(right);
        "voxel_join"
    } else if let Some((base, tool, ..)) = shape.as_voxel_cut() {
        first.tool(base);
        first.tool(tool);
        "voxel_cut"
    } else if let Some((left, right, ..)) = shape.as_voxel_common() {
        first.tool(left);
        first.tool(right);
        "voxel_common"
    } else if let Some((base, ..)) = shape.as_lattice() {
        first.tool(base);
        "lattice"
    } else if let Some((base, ..)) = shape.as_infill() {
        first.tool(base);
        "infill"
    } else if let Some((solid,)) = shape.as_surface_solid() {
        first.surface(solid)
    } else {
        "unknown_kernel_shape"
    };
    first.kind("shape", kind);
    for (key, op) in &body.then {
        let mut feature = Feature {
            key,
            origin: Origin::Authored,
            target,
            losses,
        };
        let kind = if op.as_split().is_some() {
            "split"
        } else if let Some((rounds,)) = op.as_fillet_each() {
            for (filters, _) in rounds {
                feature.filters(filters);
            }
            "fillet_each"
        } else if let Some((filter, _)) = op.as_varying_fillet() {
            feature.filters(filter);
            "varying_fillet"
        } else if let Some((filter, ..)) = op.as_uneven_chamfer() {
            feature.filters(filter);
            "uneven_chamfer"
        } else if op.as_remove_faces().is_some() {
            "remove_faces"
        } else if op.as_raised().is_some() {
            "raised"
        } else if op.as_engraved().is_some() {
            "engraved"
        } else if op.as_pierced().is_some() {
            "pierced"
        } else if op.as_any_shell().is_some() {
            "any_shell"
        } else if op.as_any_hollow().is_some() {
            "any_hollow"
        } else if op.as_any_shell_around().is_some() {
            "any_shell_around"
        } else if op.as_any_offset().is_some() {
            "any_offset"
        } else if op.as_voxel_offset().is_some() {
            "voxel_offset"
        } else if op.as_voxel_shell().is_some() {
            "voxel_shell"
        } else if op.as_simplify().is_some() {
            "simplify"
        } else if op.as_fewer_triangles().is_some() {
            "fewer_triangles"
        } else if op.as_relief_cut().is_some() {
            "relief_cut"
        } else {
            "unknown_kernel_operation"
        };
        feature.kind("shape_operation", kind);
    }
}

fn construction(body: &PlannedBody, target: ParametricTarget, losses: &mut Vec<Transfer>) {
    let first = &body.first;
    let mut feature = Feature {
        key: &first.name,
        origin: first.origin().into(),
        target,
        losses,
    };
    match &first.work {
        FirstWork::Shape(shape) => feature.shape(shape, "shape"),
        FirstWork::Mechanical(tool) => feature.mechanical(tool, "mechanical"),
        FirstWork::Pad { sketch, .. } => feature.sketch(sketch),
        FirstWork::Imported(_) => feature.loss(
            "history",
            "imported_body",
            "The part starts from an imported body whose construction nobody knows",
        ),
    }
    for step in &body.then {
        let mut feature = Feature {
            key: &step.name,
            origin: Source::from(step.origin).into(),
            target,
            losses,
        };
        match &step.work {
            Work::Pattern(pattern) => {
                let layout = match *pattern.layout {
                    PatternLayout::Linear { .. } => "linear_pattern",
                    PatternLayout::Grid { .. } => "grid_pattern",
                    PatternLayout::Circular { .. } => "circular_pattern",
                    PatternLayout::Ring { .. } => "ring_pattern",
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
                if let Depth::Drill { head, .. } = depth
                    && !target.keeps_drill_heads()
                {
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
    target: ParametricTarget,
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
            Operand::Construction(body) => construction(body, self.target, self.losses),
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
                Gear(gear) => match &gear.kind {
                    PlannedGearKind::External { .. } => "external_gear",
                    PlannedGearKind::Internal { .. } => "internal_gear",
                    PlannedGearKind::Planetary { member, .. } => match member {
                        PlannedTrainMember::Sun => "planetary_sun",
                        PlannedTrainMember::Planet => "planetary_planet",
                        PlannedTrainMember::Ring { .. } => "planetary_ring",
                    },
                },
                Spring { .. } => "spring",
            },
        );
        if let Gear(gear) = tool {
            self.gear(gear);
        }
    }

    fn gear(&mut self, gear: &PlannedGear) {
        let zero = Formula::number(0.);
        let (shifted, inner_feet) = match &gear.kind {
            PlannedGearKind::External { shift, .. } | PlannedGearKind::Internal { shift, .. } => {
                (*shift != zero, false)
            }
            PlannedGearKind::Planetary { train, .. } => (
                train.sun_shift != zero || train.planet_shift != zero,
                train.gives_way == GivesWay::InnerFeet,
            ),
        };
        let PlannedTooth {
            module: _,
            pressure_angle,
            backlash,
            clearance,
            tip_cut,
            lean,
            measured,
            undercut,
        } = &gear.tooth;
        let usual = PlannedTooth::new(gear.tooth.module.clone());
        for (option, detail, changed) in [
            (
                "pressure_angle",
                "The pressure angle",
                *pressure_angle != usual.pressure_angle,
            ),
            ("backlash", "The backlash", *backlash != usual.backlash),
            (
                "root_clearance",
                "The root clearance",
                *clearance != usual.clearance,
            ),
            ("tip_cut", "The tip cut", *tip_cut != usual.tip_cut),
            (
                "tooth_lean",
                "The lean of the teeth",
                *lean != usual.lean || *measured != usual.measured,
            ),
            (
                "undercut",
                "The allowance for undercut feet",
                *undercut != usual.undercut,
            ),
            ("profile_shift", "The profile shift", shifted),
            (
                "gives_way",
                "The room for the ring in the feet of the planets",
                inner_feet,
            ),
        ] {
            if changed {
                self.loss(
                    "gear",
                    option,
                    &format!("{detail} is fixed in the boundary"),
                );
            }
        }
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

    // report the solids that one is made from first, and give the name of the solid itself
    fn surface(&mut self, solid: &SurfaceSolid) -> &'static str {
        let mut inner = |own: &SurfaceSolid| {
            let kind = self.surface(own);
            self.kind("shape_operand", kind);
        };
        match solid {
            SurfaceSolid::Moved { base, by } => {
                inner(base);
                if let PlannedTransform::ShapeOp(op) = by {
                    self.operation(op);
                }
                "surface_motion"
            }
            SurfaceSolid::Boolean { base, tool, .. } => {
                inner(base);
                inner(tool);
                "surface_boolean"
            }
            SurfaceSolid::Split { base, .. } => {
                inner(base);
                "surface_split"
            }
            SurfaceSolid::ExtrudeTo {
                section, target, ..
            } => {
                inner(target);
                self.sketch(&section.sketch);
                "surface_extrude_to"
            }
            SurfaceSolid::OpenShell { base, .. } => {
                inner(base);
                "open_shell"
            }
            SurfaceSolid::Blend { base, tool, .. } => {
                inner(base);
                inner(tool);
                "surface_blend"
            }
            SurfaceSolid::Pattern { base, seed, .. } => {
                inner(base);
                inner(seed);
                "surface_pattern"
            }
            SurfaceSolid::Finish { base, .. } => {
                inner(base);
                "surface_finish"
            }
            SurfaceSolid::Drill { base, .. } => {
                inner(base);
                "surface_drill"
            }
            SurfaceSolid::Stock(operand) => {
                self.tool(operand);
                "surface_stock"
            }
            SurfaceSolid::Sweep { section, .. } => {
                self.sketch(&section.sketch);
                "surface_sweep"
            }
            SurfaceSolid::ShapedExtrude { section, .. } => {
                self.sketch(&section.sketch);
                "shaped_extrude"
            }
            SurfaceSolid::Worm { member, .. } => match member {
                WormMember::Wheel => "worm_wheel",
                WormMember::MeshedWorm => "meshed_worm",
            },
            SurfaceSolid::Gear { .. } => "motion_train_gear",
            SurfaceSolid::Bar { .. } => "surface_bar",
            SurfaceSolid::Surface { surface, .. } => match surface {
                PlannedSurface::Loft { sections, .. } => {
                    for section in sections {
                        self.sketch(&section.sketch);
                    }
                    "surface_loft"
                }
                PlannedSurface::Rings(_) => "surface_rings",
            },
        }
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
