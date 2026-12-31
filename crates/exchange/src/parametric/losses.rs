//! Inspect the authored plan before extrusion lowering. A failed stage must
//! not hide later operations, secondary sections or nested tool histories.
use super::{Origin, ParametricTarget, Transfer, omitted};
use feruscad_files::parametric::freeform_topo::{
    FeatureChange, FreeformBody, FreeformEdit, Planned,
};
use feruscad_files::parametric::joinery::{Change, Joinery};
use feruscad_files::parametric::surface_detail::{
    DetailSide, InlayPlace, PlannedDrawing, SkinSource, SurfaceDetail,
};
use feruscad_files::parametric::{
    CurvedSolid, Depth, DrawnSolid, FaceWork, FirstWork, Formula, Key, Operand, Origin as Source,
    PatternLayout, PatternOp, PlannedAdvancedOp as AdvancedOp,
    PlannedAdvancedShape as AdvancedShape, PlannedBody, PlannedDrillHead, PlannedEdgeFilter,
    PlannedGear, PlannedGearKind, PlannedLoop, PlannedMechanical, PlannedPart,
    PlannedProfile2d as Profile, PlannedShape as Shape, PlannedShapeOp as Op, PlannedSketch,
    PlannedSurface, PlannedTooth, PlannedTrainMember, PlannedTransform, SurfaceSolid, SweepOutline,
    Wave2EBody, Work, WormMember,
};
use feruscad_kernel::GivesWay;

pub(crate) fn history_losses(part: &PlannedPart, target: ParametricTarget) -> Vec<Transfer> {
    let mut losses = Vec::new();
    for body in part.bodies() {
        construction(body, target, &mut losses);
    }
    for (_, body) in part.recipes() {
        recipe(body, target, &mut losses);
    }
    losses
}

// The kernel recipe types expose public views through PlannedPart.
fn recipe(body: &Wave2EBody, target: ParametricTarget, losses: &mut Vec<Transfer>) {
    let mut first = Feature {
        key: &body.name,
        origin: Origin::Authored,
        target,
        losses,
    };
    let shape = &body.first;
    if let Some((solid,)) = shape.as_surface_solid() {
        first.surface(solid, "shape");
    } else if let Some((body,)) = shape.as_joinery() {
        first.joinery(body, "shape");
    } else if let Some((body,)) = shape.as_freeform() {
        first.freeform(body);
    } else {
        if let Some((sketch, _)) = shape.as_roof() {
            first.sketch(sketch);
        } else if let Some((_, _, sketch)) = shape.as_rounded_pipe() {
            first.sketch(sketch);
        } else if let Some((_, sketch, end, _)) = shape.as_extrude_to() {
            first.sketch(sketch);
            first.tool(end);
        }
        let single = [
            shape.as_stock().map(|(base,)| base),
            shape.as_lattice().map(|(base, ..)| base),
            shape.as_infill().map(|(base, ..)| base),
        ];
        let pairs = [
            shape.as_minkowski(),
            shape.as_voxel_join().map(|(a, b, _)| (a, b)),
            shape.as_voxel_cut().map(|(a, b, _)| (a, b)),
            shape.as_voxel_common().map(|(a, b, _)| (a, b)),
        ];
        let pairs = pairs.into_iter().flatten().flat_map(|(a, b)| [a, b]);
        for tool in single.into_iter().flatten().chain(pairs) {
            first.tool(tool);
        }
        first.kind("shape", shape.kind());
    }
    for (key, op) in &body.then {
        let mut feature = Feature {
            key,
            origin: Origin::Authored,
            target,
            losses,
        };
        if let Some((detail,)) = op.as_detail() {
            feature.detail(detail);
            continue;
        }
        if let Some((edit,)) = op.as_freeform_step() {
            feature.kind(
                "shape_operation",
                match &**edit {
                    FreeformEdit::Feature { change, .. } => match change {
                        FeatureChange::Move { .. } => "move_feature",
                        FeatureChange::Resize { .. } => "resize_feature",
                        FeatureChange::Sharp {}
                        | FeatureChange::Round { .. }
                        | FeatureChange::Chamfer { .. } => "change_edge",
                    },
                    FreeformEdit::VoxelRepair { .. } => "voxel_repair",
                },
            );
            continue;
        }
        if let Some((rounds,)) = op.as_fillet_each() {
            for (filters, _) in rounds {
                feature.filters(filters);
            }
        } else if let Some((filter, _)) = op.as_varying_fillet() {
            feature.filters(filter);
        } else if let Some((filter, ..)) = op.as_uneven_chamfer() {
            feature.filters(filter);
        }
        feature.kind("shape_operation", op.kind());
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

    fn surface(&mut self, solid: &SurfaceSolid, category: &'static str) {
        const INNER: &str = "shape_operand";
        let kind = match solid {
            SurfaceSolid::Stock(stock) => {
                self.tool(stock);
                "surface_stock"
            }
            SurfaceSolid::Body(body) => return recipe(body, self.target, self.losses),
            SurfaceSolid::Curved(curved) => match &**curved {
                CurvedSolid::Revolve { .. } => "curved_revolve",
                CurvedSolid::Extrude { .. } => "curved_extrude",
                CurvedSolid::Sweep(sweep) => {
                    for station in sweep.stations() {
                        if let SweepOutline::Sketch(sketch) = &station.outline {
                            self.sketch(sketch);
                        }
                    }
                    "station_sweep"
                }
                CurvedSolid::Loft(_) => "wire_loft",
                CurvedSolid::Controls(_) => "control_surface",
                CurvedSolid::Ridge { .. } => "thread_ridge",
                CurvedSolid::Tools(list) => {
                    for solid in std::iter::once(list.base()).chain(list.tools()) {
                        self.surface(solid, INNER);
                    }
                    "tool_list"
                }
                CurvedSolid::FinishWithin { base, .. } => {
                    self.surface(base, INNER);
                    "finish_within"
                }
                CurvedSolid::Split { whole, .. } => {
                    self.surface(whole, INNER);
                    "split_seams"
                }
            },
            SurfaceSolid::Drawn(drawn) => match &**drawn {
                DrawnSolid::Extrude { .. } => "drawing_extrude",
                DrawnSolid::OnFace { base, work, .. } => {
                    self.surface(base, INNER);
                    match work {
                        FaceWork::Raised(_) => "raised",
                        FaceWork::Engraved(_) => "engraved",
                        FaceWork::Pierced => "pierced",
                    }
                }
                DrawnSolid::Punch { base, section, .. } => {
                    self.surface(base, INNER);
                    self.sketch(&section.sketch);
                    "punch"
                }
                DrawnSolid::Drill { base, .. } => {
                    self.surface(base, INNER);
                    "drill"
                }
            },
            SurfaceSolid::Split { base, .. } => {
                self.surface(base, INNER);
                "surface_split"
            }
            SurfaceSolid::ExtrudeTo {
                section, target, ..
            } => {
                self.sketch(&section.sketch);
                self.surface(target, INNER);
                "surface_extrude_to"
            }
            SurfaceSolid::Sweep { section, .. } => {
                self.sketch(&section.sketch);
                "surface_sweep"
            }
            SurfaceSolid::OpenShell { base, .. } => {
                self.surface(base, INNER);
                "open_shell"
            }
            SurfaceSolid::Blend { base, tool, .. } => {
                self.surface(base, INNER);
                self.surface(tool, INNER);
                "surface_blend"
            }
            SurfaceSolid::Moved { base, by } => {
                self.surface(base, INNER);
                if let PlannedTransform::ShapeOp(op) = by {
                    self.operation(op);
                }
                "surface_motion"
            }
            SurfaceSolid::Worm { member, .. } => match member {
                WormMember::Wheel => "worm_wheel",
                WormMember::MeshedWorm => "meshed_worm",
            },
            SurfaceSolid::Gear { .. } => "motion_train_gear",
            SurfaceSolid::Bar { .. } => "surface_bar",
            SurfaceSolid::ShapedExtrude { section, .. } => {
                self.sketch(&section.sketch);
                "shaped_extrude"
            }
            SurfaceSolid::Surface { surface, .. } => match surface {
                PlannedSurface::Loft { sections, .. } => {
                    for section in sections {
                        self.sketch(&section.sketch);
                    }
                    "surface_loft"
                }
                PlannedSurface::Rings(_) => "surface_rings",
            },
            SurfaceSolid::Boolean { base, tool, .. } => {
                self.surface(base, INNER);
                self.surface(tool, INNER);
                "surface_boolean"
            }
            SurfaceSolid::Pattern { base, seed, .. } => {
                self.surface(base, INNER);
                self.surface(seed, INNER);
                "surface_pattern"
            }
            SurfaceSolid::Finish { base, .. } => {
                self.surface(base, INNER);
                "surface_finish"
            }
            SurfaceSolid::Drill { base, .. } => {
                self.surface(base, INNER);
                "surface_drill"
            }
        };
        self.kind(category, kind);
    }

    fn joinery(&mut self, body: &Joinery, category: &'static str) {
        const INNER: &str = "shape_operand";
        let kind = match body {
            Joinery::Stock(stock) => {
                self.tool(stock);
                "stock"
            }
            Joinery::Part { bodies, .. } => {
                for (_, body) in bodies {
                    self.joinery(body, INNER);
                }
                "part"
            }
            Joinery::Pin { stock, .. } => {
                self.joinery(stock, INNER);
                "pin"
            }
            Joinery::Lap { stock, .. } => {
                self.joinery(stock, INNER);
                "lap"
            }
            Joinery::Joint { changes, .. } => {
                for change in changes {
                    match change {
                        Change::Join(body) | Change::Cut(body) => self.joinery(body, INNER),
                        Change::Latch { .. } => self.kind(INNER, "latch"),
                    }
                }
                "joint"
            }
            Joinery::Move { stock, .. } => {
                self.joinery(stock, INNER);
                "move"
            }
            Joinery::Boolean { base, tool, .. } => {
                self.joinery(base, INNER);
                self.joinery(tool, INNER);
                "boolean"
            }
        };
        self.kind(category, kind);
    }

    fn freeform(&mut self, body: &FreeformBody<Planned>) {
        let (sketches, stocks) = body.sketches_and_stocks();
        for sketch in sketches {
            self.sketch(sketch);
        }
        for stock in stocks {
            self.tool(stock);
        }
        let kind = match body {
            FreeformBody::Stock { .. } => "stock",
            FreeformBody::ShapedExtrude { .. } => "shaped_extrude",
            FreeformBody::Surface { .. } => "free_surface",
            FreeformBody::Implicit { .. } => "implicit",
            FreeformBody::TrimFrame { .. } => "trim_frame",
            FreeformBody::VoxelRepair { .. } => "voxel_repair",
        };
        self.kind("shape", kind);
    }

    fn detail(&mut self, detail: &SurfaceDetail) {
        let kind = match detail {
            SurfaceDetail::Drawn { side, .. } => match side {
                DetailSide::Raised => "raised",
                DetailSide::Engraved => "engraved",
            },
            SurfaceDetail::Pierced { .. } => "pierced",
            SurfaceDetail::Along { side, .. } => match side {
                DetailSide::Raised => "raised_along",
                DetailSide::Engraved => "engraved_along",
            },
            SurfaceDetail::Grip { .. } => "grip",
            SurfaceDetail::Texture { .. } => "texture",
            SurfaceDetail::Inlay { .. } => "inlay",
        };
        let (drawing, on) = match detail {
            SurfaceDetail::Drawn { drawing, on, .. } | SurfaceDetail::Pierced { drawing, on } => {
                (Some(drawing), Some(on))
            }
            SurfaceDetail::Along { drawing, .. } => (Some(drawing), None),
            SurfaceDetail::Grip { on, .. } | SurfaceDetail::Texture { on, .. } => (None, Some(on)),
            SurfaceDetail::Inlay { drawing, place, .. } => (
                Some(drawing),
                match place {
                    InlayPlace::On(on) => Some(&**on),
                    InlayPlace::Along(_) => None,
                },
            ),
        };
        if let Some(drawing) = drawing {
            self.drawing(drawing);
        }
        if let Some(SkinSource::Solid(solid)) = on.map(|on| &on.of) {
            self.surface(solid, "shape_operand");
        }
        self.kind("shape_operation", kind);
    }

    fn drawing(&mut self, drawing: &PlannedDrawing) {
        match drawing {
            PlannedDrawing::Sketch(sketch) => self.sketch(sketch),
            PlannedDrawing::Text(_) => {}
            PlannedDrawing::Combined { drawings, .. } => {
                for drawing in drawings {
                    self.drawing(drawing);
                }
            }
            PlannedDrawing::Moved { drawing, .. } | PlannedDrawing::Centered(drawing) => {
                self.drawing(drawing)
            }
        }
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
