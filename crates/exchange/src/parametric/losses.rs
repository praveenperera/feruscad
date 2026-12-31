//! Inspect the authored plan before extrusion lowering. A failed stage must
//! not hide later operations, secondary sections or nested tool histories.
use super::{Origin, ParametricTarget, Transfer, omitted};
use feruscad_files::parametric::freeform_topo::{
    Closing, Curve, FeatureChange, PathFrame, PathSize, Surface, SurfacePath, Wiring,
};
use feruscad_files::parametric::solid_op::{EdgeChoice, JointChange};
use feruscad_files::parametric::surface_detail::{
    DetailSide, InlayPlace, PlannedSkin, SkinSource, SurfaceDetail,
};
use feruscad_files::parametric::terms::Planned;
use feruscad_files::parametric::{
    Boolean, Depth, EdgeFinish, FirstWork, Formula, Key, Operand, Origin as Source, PatternLayout,
    PatternOp, PlannedAdvancedOp as AdvancedOp, PlannedAdvancedShape as AdvancedShape, PlannedBody,
    PlannedDrawing, PlannedDrillHead, PlannedEdgeFilter, PlannedGear, PlannedGearKind, PlannedLoop,
    PlannedMechanical, PlannedPart, PlannedProfile2d as Profile, PlannedShape as Shape,
    PlannedShapeOp as Op, PlannedSketch, PlannedSolid, PlannedSolidEdit, PlannedTooth,
    PlannedTrainMember, PlannedTransform, SolidEdit, SolidOp, SolidRecipe, Work, WormMember,
};
use feruscad_kernel::GivesWay;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecipeItem {
    First,
    Step,
    Operand,
}

impl RecipeItem {
    fn category(self) -> &'static str {
        match self {
            Self::First => "shape",
            Self::Step => "shape_operation",
            Self::Operand => "shape_operand",
        }
    }
}

pub(crate) fn history_losses(part: &PlannedPart, target: ParametricTarget) -> Vec<Transfer> {
    let mut losses = Vec::new();
    for body in part.bodies() {
        construction(body, target, &mut losses);
    }
    for (_, body) in part.recipes() {
        recipe(body, target, &mut losses);
    }
    if part.planned_split().is_some() {
        Feature::authored(&part.name, target, &mut losses).kind("shape", "split_seams");
    }
    losses
}

fn recipe(recipe: &SolidRecipe, target: ParametricTarget, losses: &mut Vec<Transfer>) {
    Feature::authored(&recipe.name, target, losses).solid(&recipe.first, RecipeItem::First);
    for (key, edit) in &recipe.then {
        Feature::authored(key, target, losses).edit(edit, RecipeItem::Step);
    }
}

/// Whether the outline of a sweep follows straight runs with rounded corners
pub(super) fn is_rounded_pipe(path: &Wiring<Planned>) -> bool {
    matches!(path.pieces.as_slice(), [Curve::Bent { .. }])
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
        FirstWork::Imported(_) => feature.imported(),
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

impl<'a> Feature<'a> {
    fn authored(key: &'a Key, target: ParametricTarget, losses: &'a mut Vec<Transfer>) -> Self {
        Self {
            key,
            origin: Origin::Authored,
            target,
            losses,
        }
    }

    fn loss(&mut self, property: &'static str, reason: &'static str, detail: &str) {
        self.losses.push(Transfer {
            origin: self.origin,
            ..omitted(self.key, property, reason).detail(detail)
        });
    }

    fn imported(&mut self) {
        self.loss(
            "history",
            "imported_body",
            "The imported body has no construction history",
        );
    }

    fn solid(&mut self, solid: &PlannedSolid, item: RecipeItem) {
        let kind = match solid {
            SolidOp::Stock { solid } => {
                self.tool(&solid.0);
                if item == RecipeItem::Operand {
                    "surface_stock"
                } else {
                    "stock"
                }
            }
            SolidOp::Imported { .. } => return self.imported(),
            SolidOp::Steps { recipe: own } => return recipe(&own.0, self.target, self.losses),
            SolidOp::Edited { base, edit } => {
                self.operand(&base.0);
                return self.edit(edit, item);
            }
            SolidOp::Boolean { base, op: _, tools } => {
                self.operand(&base.0);
                for tool in tools {
                    self.operand(&tool.0);
                }
                match tools.as_slice() {
                    [_] => "surface_boolean",
                    _ => "tool_list",
                }
            }
            SolidOp::Blend { base, tool, .. } => {
                self.operand(&base.0);
                self.operand(&tool.0);
                "surface_blend"
            }
            SolidOp::Voxel { base, op, tool, .. } => {
                self.operand(&base.0);
                self.operand(&tool.0);
                match op {
                    Boolean::Join => "voxel_join",
                    Boolean::Cut => "voxel_cut",
                    Boolean::Common => "voxel_common",
                }
            }
            SolidOp::Minkowski { base, tool } => {
                self.operand(&base.0);
                self.operand(&tool.0);
                "minkowski"
            }
            SolidOp::Pattern { base, seed, .. } => {
                self.operand(&base.0);
                self.operand(&seed.0);
                "surface_pattern"
            }
            SolidOp::Extrude { area, shaping, .. } => {
                self.drawing(&area.0.drawing);
                match (shaping, &area.0.drawing) {
                    (Some(_), _) => "shaped_extrude",
                    (None, PlannedDrawing::Strokes(_)) => "curved_extrude",
                    (None, _) => "drawing_extrude",
                }
            }
            SolidOp::ExtrudeTo { area, target, .. } => {
                self.drawing(&area.0.drawing);
                self.operand(&target.0);
                "surface_extrude_to"
            }
            SolidOp::Revolve { area, .. } => {
                self.drawing(&area.0.drawing);
                "curved_revolve"
            }
            SolidOp::Sweep {
                outline,
                path,
                frame,
                twist: _,
            } => {
                self.drawing(&outline.0);
                self.wiring(path);
                self.path_frame(frame);
                if is_rounded_pipe(path) {
                    "rounded_pipe"
                } else {
                    "surface_sweep"
                }
            }
            SolidOp::SweepBetween { stations, path, .. } => {
                for station in stations {
                    self.drawing(&station.outline.0);
                }
                self.wiring(path);
                "station_sweep"
            }
            SolidOp::Surface { surface, closing } => {
                self.surface(surface);
                match (surface, closing) {
                    (Surface::Loft { .. }, Closing::Filled {}) => "wire_loft",
                    (Surface::Controls { .. }, Closing::Filled {}) => "control_surface",
                    _ => "free_surface",
                }
            }
            SolidOp::Ridge { .. } => "thread_ridge",
            SolidOp::Bar { .. } => "surface_bar",
            SolidOp::Frame { trim: None, .. } => "frame",
            SolidOp::Frame {
                trim: Some(trim), ..
            } => {
                self.operand(&trim.0);
                "trim_frame"
            }
            SolidOp::Roof { outline, .. } => {
                self.drawing(&outline.0);
                "roof"
            }
            SolidOp::Relief { .. } => "relief",
            SolidOp::Polyhedron { .. } => "polyhedron",
            SolidOp::PointHull { .. } => "point_hull",
            SolidOp::Implicit { .. } => "implicit",
            SolidOp::RepairedTriangles { .. } => "voxel_repair",
            SolidOp::Joint { changes, .. } => {
                for change in changes {
                    match change {
                        JointChange::Join { tool } | JointChange::Cut { tool } => {
                            self.operand(&tool.0);
                        }
                        JointChange::Latch { .. } => {
                            self.kind(RecipeItem::Operand.category(), "latch")
                        }
                    }
                }
                "joint"
            }
            SolidOp::Worm { member, .. } => match member {
                WormMember::Wheel => "worm_wheel",
                WormMember::MeshedWorm => "meshed_worm",
                WormMember::Worm => "worm",
            },
            SolidOp::RackDrive { .. } => "gear_drive",
            SolidOp::StepDrive { .. } => "step_drive",
            SolidOp::PlanetaryDrive { .. } => "planetary_gears",
        };
        self.kind(item.category(), kind);
    }

    fn operand(&mut self, solid: &PlannedSolid) {
        self.solid(solid, RecipeItem::Operand);
    }

    fn edit(&mut self, edit: &PlannedSolidEdit, item: RecipeItem) {
        let kind = match edit {
            SolidEdit::Move { by } => {
                if let PlannedTransform::ShapeOp(op) = &by.0 {
                    self.operation(op);
                }
                "surface_motion"
            }
            SolidEdit::Split { .. } if item == RecipeItem::Operand => "surface_split",
            SolidEdit::Split { .. } => "split",
            SolidEdit::Drill { .. } => "surface_drill",
            SolidEdit::Punch { area, .. } => {
                self.drawing(&area.0.drawing);
                "punch"
            }
            SolidEdit::Finish { finish, edges, .. } => match (edges, finish) {
                (EdgeChoice::Within { .. }, _) => "finish_within",
                _ if item == RecipeItem::Operand => "surface_finish",
                (_, EdgeFinish::Fillet) => "fillet",
                (_, EdgeFinish::Chamfer) => "chamfer",
            },
            SolidEdit::OpenShell { .. } => "open_shell",
            SolidEdit::Pin { .. } => "pin",
            SolidEdit::Lap { .. } => "lap",
            SolidEdit::Detail { detail } => self.detail(detail),
            SolidEdit::Feature { change, .. } => match change {
                FeatureChange::Move { .. } => "move_feature",
                FeatureChange::Resize { .. } => "resize_feature",
                FeatureChange::Sharp {}
                | FeatureChange::Round { .. }
                | FeatureChange::Chamfer { .. } => "change_edge",
            },
            SolidEdit::VoxelRepair { .. } => "voxel_repair",
            SolidEdit::VoxelOffset { .. } => "voxel_offset",
            SolidEdit::VoxelShell { .. } => "voxel_shell",
            SolidEdit::Lattice { .. } => "lattice",
            SolidEdit::Infill { .. } => "infill",
            SolidEdit::AnyShell { .. } => "any_shell",
            SolidEdit::AnyShellAround { .. } => "any_shell_around",
            SolidEdit::AnyHollow { .. } => "any_hollow",
            SolidEdit::AnyOffset { .. } => "any_offset",
            SolidEdit::Simplify {} => "simplify",
            SolidEdit::FewerTriangles { .. } => "fewer_triangles",
            SolidEdit::ReliefCut { .. } => "relief_cut",
            SolidEdit::FilletEach { rounds } => {
                for round in rounds {
                    self.filters(&round.edges.0);
                }
                "fillet_each"
            }
            SolidEdit::VaryingFillet { edges, .. } => {
                self.filters(&edges.0);
                "varying_fillet"
            }
            SolidEdit::UnevenChamfer { edges, .. } => {
                self.filters(&edges.0);
                "uneven_chamfer"
            }
            SolidEdit::RemoveFaces { .. } => "remove_faces",
        };
        self.kind(item.category(), kind);
    }

    fn detail(&mut self, detail: &SurfaceDetail<Planned>) -> &'static str {
        match detail {
            SurfaceDetail::Drawn {
                drawing, on, side, ..
            } => {
                self.drawing(&drawing.0);
                self.skin(on);
                match side {
                    DetailSide::Raised => "raised",
                    DetailSide::Engraved => "engraved",
                }
            }
            SurfaceDetail::Pierced { drawing, on } => {
                self.drawing(&drawing.0);
                self.skin(on);
                "pierced"
            }
            SurfaceDetail::Along { drawing, side, .. } => {
                self.drawing(&drawing.0);
                match side {
                    DetailSide::Raised => "raised_along",
                    DetailSide::Engraved => "engraved_along",
                }
            }
            SurfaceDetail::Grip { on, .. } => {
                self.skin(on);
                "grip"
            }
            SurfaceDetail::Texture { on, .. } => {
                self.skin(on);
                "texture"
            }
            SurfaceDetail::Inlay { drawing, place, .. } => {
                self.drawing(&drawing.0);
                match place {
                    InlayPlace::On { on } => self.skin(on),
                    InlayPlace::Along { .. } => {}
                }
                "inlay"
            }
        }
    }

    fn skin(&mut self, skin: &PlannedSkin) {
        match &skin.of {
            SkinSource::Solid { solid } => self.operand(&solid.0),
            SkinSource::Current {} | SkinSource::Feature { .. } => {}
        }
    }

    fn drawing(&mut self, drawing: &PlannedDrawing) {
        for sketch in drawing.sketches() {
            self.sketch(sketch);
        }
    }

    fn wiring(&mut self, wiring: &Wiring<Planned>) {
        for piece in &wiring.pieces {
            match piece {
                Curve::Loop { area } => self.drawing(&area.0.drawing),
                Curve::Lines { .. }
                | Curve::Through { .. }
                | Curve::Ring { .. }
                | Curve::Bezier { .. }
                | Curve::Arc { .. }
                | Curve::Tangent { .. }
                | Curve::Bent { .. }
                | Curve::Circle { .. }
                | Curve::Ellipse { .. }
                | Curve::Helix { .. }
                | Curve::Drawn { .. } => {}
            }
        }
    }

    fn path_frame(&mut self, frame: &PathFrame<Planned>) {
        match frame {
            PathFrame::Toward { path } => self.wiring(path),
            PathFrame::Steady {} | PathFrame::Bending {} | PathFrame::Upright { .. } => {}
        }
    }

    fn surface_path(&mut self, along: &SurfacePath<Planned>) {
        self.wiring(&along.path);
        self.path_frame(&along.frame);
        match &along.size {
            PathSize::WidthTo { path } | PathSize::ReachTo { path } => self.wiring(path),
            PathSize::Guides {
                right,
                left,
                top,
                bottom,
            } => {
                for guide in [right, left, top, bottom].into_iter().flatten() {
                    self.wiring(guide);
                }
            }
            PathSize::Same {}
            | PathSize::To { .. }
            | PathSize::EasedTo { .. }
            | PathSize::Stops { .. }
            | PathSize::EvenStops { .. } => {}
        }
    }

    fn surface(&mut self, surface: &Surface<Planned>) {
        match surface {
            Surface::Through { .. } | Surface::Near { .. } | Surface::Controls { .. } => {}
            Surface::Loft {
                outlines, guides, ..
            } => {
                for wiring in outlines.iter().chain(guides) {
                    self.wiring(wiring);
                }
            }
            Surface::Sweep { outline, along } => {
                self.drawing(&outline.0);
                self.surface_path(along);
            }
            Surface::SweepBetween { stops, along } => {
                for stop in stops {
                    self.drawing(&stop.outline.0);
                }
                self.surface_path(along);
            }
            Surface::Patch {
                outline, guides, ..
            } => {
                for wiring in std::iter::once(outline).chain(guides) {
                    self.wiring(wiring);
                }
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
            Operand::Shape(shape) => self.shape(shape, RecipeItem::Operand.category()),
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
                        PlannedTrainMember::Sun { .. } => "planetary_sun",
                        PlannedTrainMember::Planet { .. } => "planetary_planet",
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
