//! Write authored constraints and dimensions before considering fixed geometry.
//! Strict mode rejects any step that would need a fixed solid.

mod connector;
mod relations;
mod sketch;
mod solid;

use std::borrow::Cow;
use std::collections::HashMap;

use feruscad_kernel::{FacePart, Placement, Solid};

use self::connector::{Source, Steps};
use self::relations::Relating;
use super::object::{Depth as Cut, Id, Kind, Objects, Seams};
use super::shape::Shape;
use super::{
    FcstdAssemblyReport, FcstdFile, FcstdModel, FcstdPaint, Grouped, Planner, archive, assemble,
    brep, read,
};
use crate::PartName;
use crate::history::parametric::ConstructionScope;
use crate::history::sketch::Sketched;
use crate::history::{Finish, Similarity, Step};
use crate::parametric::{
    Depth, FirstWork, Formula, FormulaExpr, FormulaOp, HistoryMode, Key, Operand, OutputError,
    Parameters, PatternLayout, PlacedPart, PlannedAdvancedOp, PlannedBody, PlannedDrillHead,
    PlannedLoop, PlannedPlane, PlannedShapeOp, PlannedTransform, Rebuilt, RebuiltBody, Support,
    Work,
};

type Bindings = Vec<(String, String)>;

// parameters use the model's storage units, with units attached at the consuming property
fn expression(expr: &FormulaExpr, prefix: &str) -> Result<String, Reason> {
    let render = |e: &FormulaExpr| expression(e, prefix);
    Ok(match expr {
        // Parameters checks the domain before we serialize the driving value.
        FormulaExpr::PositiveLength(inner) => render(inner)?,
        FormulaExpr::Value(q) => q.value.to_string(),
        FormulaExpr::Parameter(key) => format!("{prefix}p_{key}"),
        FormulaExpr::Negative(e) => format!("(-{})", render(e)?),
        FormulaExpr::Absolute(e) => format!("abs({})", render(e)?),
        FormulaExpr::Sin(e) => format!("sin({})", render(e)?),
        FormulaExpr::Cos(e) => format!("cos({})", render(e)?),
        FormulaExpr::Tan(e) => format!("tan({})", render(e)?),
        FormulaExpr::Sqrt(e) => format!("sqrt({})", render(e)?),
        FormulaExpr::Floor(e) => format!("floor({})", render(e)?),
        FormulaExpr::Squared(e) => format!("({} ^ 2)", render(e)?),
        FormulaExpr::Both(a, op, b) => {
            let (a, b) = (render(a)?, render(b)?);
            let sign = match op {
                FormulaOp::Plus => "+",
                FormulaOp::Minus => "-",
                FormulaOp::Times => "*",
                FormulaOp::Over => "/",
                FormulaOp::Minimum => return Ok(format!("min({a}; {b})")),
                FormulaOp::Maximum => return Ok(format!("max({a}; {b})")),
            };
            format!("({a} {sign} {b})")
        }
    })
}

fn bind(bindings: &mut Bindings, path: String, formula: &Formula) -> Result<(), Reason> {
    if !formula.is_fixed() {
        bindings.push((
            path,
            format!("({}) * 1 mm", expression(formula.view(), "Parameters.")?),
        ));
    }
    Ok(())
}

fn bind_along_normal(
    bindings: &mut Bindings,
    plane: feruscad_kernel::Plane,
    offset: &Formula,
) -> Result<(), Reason> {
    if !offset.is_fixed() {
        let v = plane.normal().vector();
        for (axis, n) in [("x", v.x), ("y", v.y), ("z", v.z)] {
            if n != 0. {
                bind(
                    bindings,
                    format!("Placement.Base.{axis}"),
                    &(offset.clone() * n),
                )?;
            }
        }
    }
    Ok(())
}

fn bind_plane(
    plane: &PlannedPlane,
    resolved: feruscad_kernel::Plane,
    bindings: &mut Bindings,
) -> Result<(), Reason> {
    match plane {
        PlannedPlane::Canonical { offset, .. } => {
            if let Some(offset) = offset.as_deref() {
                bind_along_normal(bindings, resolved, offset)?;
            }
            Ok(())
        }
        PlannedPlane::Axial { .. } => Err("cylinder axis cannot be bound in FreeCAD"),
        PlannedPlane::Facing(facing) => {
            if !facing.normal.is_fixed() || facing.x.as_ref().is_some_and(|dir| !dir.is_fixed()) {
                return Err("parametric datum plane orientation cannot be bound in FreeCAD");
            }
            for (axis, coord) in [
                ("x", &facing.origin[0]),
                ("y", &facing.origin[1]),
                ("z", &facing.origin[2]),
            ] {
                bind(bindings, format!("Placement.Base.{axis}"), coord)?;
            }
            Ok(())
        }
    }
}

// The shared transfer list covers printer profiles and requirement IDs.
// Keep the selection and the limits of the exported equations visible in
// FreeCAD too, even for documents without numeric parameters.
fn export_comment(built: &Rebuilt) -> String {
    let model = built.model();
    let parameters = model.parameters();
    let mut notes = Vec::new();
    for (key, _, selected) in parameters.choices() {
        notes.push(format!(
            "Choice {key} = {selected:?} at export. Change in FerusCAD and re-export."
        ));
    }
    notes.extend(parameters.drawn_notes());
    for (name, _) in parameters.formulas() {
        if let Some((choice, arms)) = parameters.choice_rule(name) {
            let rule = if arms.is_some() {
                "lookup"
            } else {
                "calibrated fit gap"
            };
            notes.push(format!(
                "p_{name} uses only the selected {rule} for {choice}."
            ));
        }
    }
    for part in model.parts() {
        let m = &part.manufacturing;
        let fields = [
            ("auto_supports", m.auto_supports),
            ("auto_brim", m.auto_brim),
            ("brim", m.brim.is_some()),
            ("plate", m.plate.is_some()),
            ("spot", m.spot.is_some()),
            ("most_overhang", m.most_overhang.is_some()),
            ("least_contact", m.least_contact.is_some()),
            ("most_reach", m.most_reach.is_some()),
            ("body_gap", m.body_gap.is_some()),
        ];
        let omitted: Vec<_> = fields
            .into_iter()
            .filter_map(|(field, set)| set.then_some(field))
            .collect();
        if !omitted.is_empty() {
            notes.push(format!(
                "Manufacturing settings omitted for {} ({}).",
                part.name,
                omitted.join(", ")
            ));
        }
    }
    for (req, _) in model.requirements() {
        let kind = if parameters.is_fit_of(&req.name) {
            "fit_of"
        } else if parameters.is_keeps_clear(&req.name) {
            "keeps_clear"
        } else {
            continue;
        };
        notes.push(format!(
            "FreeCAD does not enforce {kind} {}. Recheck after editing.",
            req.name
        ));
    }
    notes.join(" ")
}

fn variables(objects: &mut Objects, built: &Rebuilt) -> Result<(), OutputError> {
    let model = built.model();
    let parameters = model.parameters();
    objects.comment = export_comment(built);
    if parameters.formulas().is_empty() {
        return Ok(());
    }
    // A choice has already been lowered to its active formula. Keep its
    // numeric dependencies together in a VarSet, including printer rules.
    // Preserve the spreadsheet API of existing non-choice documents.
    let sheet = parameters.choices().next().is_none()
        && (model.printer().is_some()
            || model
                .parts()
                .iter()
                .flat_map(|part| part.bodies())
                .any(|body| {
                    body.uses_freecad_spreadsheet()
                        || body.members().iter().filter_map(|m| m.sketch).any(|s| {
                            std::iter::once(s.outline())
                                .chain(s.holes())
                                .any(|l| matches!(l, PlannedLoop::Profile2d(_)))
                        })
                }));
    if sheet {
        let mut cells = Vec::new();
        for (key, f) in parameters.formulas() {
            let content = if f.is_fixed() {
                parameters
                    .value(key)
                    .map_err(|e| OutputError::History(e.to_string()))?
                    .value
                    .to_string()
            } else {
                format!(
                    "={}",
                    expression(f.view(), "").map_err(|why| OutputError::History(why.into()))?
                )
            };
            cells.push((format!("p_{key}"), content));
        }
        objects.add_hidden(Kind::Sheet(cells));
        return Ok(());
    }
    let mut values = Vec::new();
    let mut bindings = Vec::new();
    for (name, f) in parameters.formulas() {
        let property = format!("p_{name}");
        let value = parameters
            .value(name)
            .map_err(|e| OutputError::History(e.to_string()))?;
        values.push((property.clone(), value.value));
        if !f.is_fixed() {
            bindings.push((
                property,
                expression(f.view(), ".").map_err(|why| OutputError::History(why.into()))?,
            ));
        }
    }
    let id = objects.add_hidden(Kind::Variables(values));
    objects.bind(id, bindings);
    Ok(())
}

enum Action {
    Pad(f64),
    Pocket(Cut),
}

struct Profile {
    place: Placement,
    sketch: Sketched,
    ellipse: Option<super::object::Ellipse>,
    bindings: Bindings,
}

enum Feature {
    Part(Box<solid::Native>),
    Move {
        place: Placement,
        bindings: Bindings,
    },
    Sweep {
        profile: Profile,
        action: Action,
        bindings: Bindings,
    },
    Dress {
        edges: Vec<usize>,
        finish: Finish,
        bindings: Bindings,
    },
}

fn dressing(shape: Shape) -> Option<(Vec<usize>, Finish)> {
    match shape {
        Shape::Finished { edges, finish, .. } => Some((edges, finish)),
        Shape::Cut { base, .. } => dressing(*base),
        Shape::Join(all) => dressing(all.into_iter().next()?),
        _ => None,
    }
}

type Reason = &'static str;

fn feature(
    plan: &PlannedBody,
    part: &RebuiltBody,
    row: usize,
    fixed: usize,
    parameters: &Parameters,
) -> Result<Feature, Reason> {
    let stage = &part.steps[row];
    if row == 0 {
        match &plan.first.work {
            FirstWork::Mechanical(m) => return Err(solid::mechanical(m)),
            FirstWork::Shape(shape) => {
                return solid::shape(shape, part, parameters)
                    .map(Box::new)
                    .map(Feature::Part);
            }
            _ => {}
        }
    } else {
        match &plan.then[row - 1].work {
            Work::Pattern(pattern) => {
                return Err(match pattern.layout.as_ref() {
                    PatternLayout::Linear { .. } => {
                        "linear pattern fixed because repetition and spacing cannot be bound"
                    }
                    PatternLayout::Grid { .. } => {
                        "grid pattern fixed because row and column dependencies cannot be bound"
                    }
                    PatternLayout::Circular { .. } | PatternLayout::Ring { .. } => {
                        "circular pattern fixed because count and angular placement cannot be bound"
                    }
                });
            }
            Work::Move(PlannedTransform::ShapeOp(op)) => {
                return Err(match op.as_ref() {
                    PlannedShapeOp::Resize { .. } => {
                        "resize fixed because axis scaling cannot be bound"
                    }
                    PlannedShapeOp::Shell { .. } => {
                        "shell fixed because open faces lack stable FreeCAD references"
                    }
                    PlannedShapeOp::Hollow { .. } => {
                        "hollow fixed because closed internal walls require a separate tool"
                    }
                    PlannedShapeOp::Offset { .. } => {
                        "offset fixed because corner joins may differ in FreeCAD"
                    }
                    PlannedShapeOp::Mirror(_) => {
                        "intermediate mirror fixed because it cannot be a PartDesign tip"
                    }
                    PlannedShapeOp::Advanced(adv) => match adv.as_ref() {
                        PlannedAdvancedOp::Blend { .. } => {
                            "blend fixed because smooth union sampling cannot be bound"
                        }
                        PlannedAdvancedOp::ShellAround { .. } => {
                            "outward shell fixed because open faces lack stable FreeCAD references"
                        }
                        PlannedAdvancedOp::Thicken { .. } => {
                            "thicken fixed because face selections lack stable FreeCAD references"
                        }
                        PlannedAdvancedOp::Draft { .. } => {
                            "draft fixed because neutral plane and face selections cannot be bound"
                        }
                        PlannedAdvancedOp::Stretch { .. } => {
                            "stretch fixed because split-plane deformation has no FreeCAD feature"
                        }
                        PlannedAdvancedOp::MoveFaces { .. } => {
                            "move faces fixed because face offsets lack stable FreeCAD references"
                        }
                        PlannedAdvancedOp::PushFaces { .. } => {
                            "push faces fixed because face regions lack stable FreeCAD references"
                        }
                        PlannedAdvancedOp::RoundFiltered { .. } => {
                            "filtered fillet fixed because edge queries cannot be bound in FreeCAD"
                        }
                        PlannedAdvancedOp::ChamferFiltered { .. } => {
                            "filtered chamfer fixed because edge queries cannot be bound in FreeCAD"
                        }
                    },
                });
            }
            Work::Boolean {
                tool: Operand::Mechanical(m),
                ..
            } => return Err(solid::mechanical(m)),
            Work::Boolean {
                tool: Operand::Shape(_),
                ..
            } => {
                return Err(
                    "Boolean with a free shape tool fixed because the tool is not a PartDesign extrusion",
                );
            }
            _ => {}
        }
        if fixed == 0 && matches!(plan.first.work, FirstWork::Shape(_)) {
            return Err(
                "Part feature and dependent operation fixed because the source is outside PartDesign",
            );
        }
    }
    if !matches!(stage.solid.bodies(), Ok(bodies) if bodies.len()==1) {
        return Err("PartDesign needs a single connected solid");
    }
    let mut bindings = Vec::new();
    let (name, origin) = plan.step(row).ok_or("missing feature")?;
    let (sketch, support_plane, support_face, action, tool) = if row == 0 {
        let FirstWork::Pad {
            on, sketch, height, ..
        } = &plan.first.work
        else {
            return Err("imported solid has no construction history");
        };
        let Step::Prism(p) = stage.history.step() else {
            return Err("missing pad");
        };
        bind(&mut bindings, "Length".into(), height)?;
        (sketch, Some(on), None, Action::Pad(p.height), p)
    } else {
        match &plan.then[row - 1].work {
            Work::Pattern(_) => return Err("pattern features cannot be bound in FreeCAD"),
            // A Body placement acts on every child, including earlier sketches.
            Work::Move(by) => {
                if row != plan.then.len() || fixed == row {
                    return Err("only final moves of editable bodies can use the body placement");
                }
                return Ok(Feature::Move {
                    place: by
                        .resolve(parameters)
                        .map_err(|_| "invalid body placement")?,
                    bindings: move_bindings(by)?,
                });
            }
            Work::Boolean { op, .. } => return Err(op.extrusion_limit()),
            Work::Pad { on, sketch, height } => {
                let Step::Join(all) = stage.history.step() else {
                    return Err("missing union");
                };
                let Some(Step::Prism(p)) = all.last().map(|tool| tool.step()) else {
                    return Err("missing added pad");
                };
                bind(&mut bindings, "Length".into(), height)?;
                let (plane, face) = match on {
                    Support::Plane(p) => (Some(p), None),
                    Support::Face(f) => (None, Some((f, None))),
                    Support::FaceOffset { face, offset } => {
                        (None, Some((face, Some(offset.as_ref()))))
                    }
                };
                (sketch, plane, face, Action::Pad(p.height), p)
            }
            Work::Pocket { on, sketch, depth } => {
                if matches!(depth, Depth::Drill { head, .. } if *head != PlannedDrillHead::Plain) {
                    return Err("a drill head cannot be bound in FreeCAD");
                }
                let Step::Cut { tools, .. } = stage.history.step() else {
                    return Err("missing subtraction");
                };
                let Some(Step::Prism(p)) = tools.first().map(|tool| tool.step()) else {
                    return Err("missing pocket");
                };
                let cut = match depth {
                    Depth::Drill { .. } => return Err("drill requires a matching pocket"),
                    Depth::Through => Cut::OneSided { reversed: false },
                    // The prism keeps the sketch axes. Positive travel sets Reversed
                    // on the pocket, while Length is always a positive dimension.
                    Depth::Blind(f) | Depth::AlongNormal(f) => {
                        bind(&mut bindings, "Length".into(), f)?;
                        Cut::Blind(p.height)
                    }
                };
                let (plane, face) = match on {
                    Support::Plane(p) => (Some(p), None),
                    Support::Face(f) => (None, Some((f, None))),
                    Support::FaceOffset { face, offset } => {
                        (None, Some((face, Some(offset.as_ref()))))
                    }
                };
                (sketch, plane, face, Action::Pocket(cut), p)
            }
            Work::Round { radius: f, .. } | Work::Chamfer { size: f, .. } => {
                let broken =
                    "broken dependency: edge cannot be identified uniquely on the editable pad";
                if fixed != 0 {
                    return Err(broken);
                }
                let shape = Shape::of(&stage.history, Similarity::NONE).map_err(|_| broken)?;
                let (edges, finish) = dressing(shape).ok_or(broken)?;
                let property = match finish {
                    Finish::Round(_) => "Radius",
                    Finish::Chamfer(_) => "Size",
                };
                bind(&mut bindings, property.into(), f)?;
                return Ok(Feature::Dress {
                    edges,
                    finish,
                    bindings,
                });
            }
        }
    };
    if matches!(action, Action::Pad(h) if h < 0.) {
        return Err("negative pad height cannot be bound in FreeCAD");
    }
    let state = part
        .sketches
        .iter()
        .find(|s| s.feature == *name)
        .ok_or("missing solved sketch")?;
    let (drawn, ellipse, mut rules) =
        sketch::translate(sketch, state, &tool.drawing, origin, parameters)
            .ok_or_else(|| sketch::loss(sketch, parameters))?;
    if let Some(plane) = support_plane {
        bind_plane(plane, state.plane, &mut rules)?;
    } else if let Some((face, face_offset)) = support_face {
        let broken = "broken dependency: sketch support is not a unique, transferable face";
        if fixed != 0
            || part.steps[row - 1]
                .solid
                .topology()
                .ok()
                .and_then(|t| t.named_face(face).ok().map(|_| ()))
                .is_none()
        {
            return Err(broken);
        }
        let FirstWork::Pad {
            on: base_on,
            height,
            sketch: base,
            ..
        } = &plan.first.work
        else {
            return Err(broken);
        };
        if face.feature_name() != plan.first.name.as_str() {
            return Err(broken);
        }
        let extra = face_offset.cloned().unwrap_or_else(|| Formula::mm(0.));
        // The IR projects the world origin onto the face. Bind that signed
        // distance, including the extra travel along the outward normal.
        let n = state.plane.normal().vector();
        let start = match base_on {
            PlannedPlane::Canonical { offset, .. } => {
                let d = offset
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(|| Formula::mm(0.));
                match face.selection() {
                    FacePart::Start => -d,
                    FacePart::End => d,
                    FacePart::Side { .. } => Formula::mm(0.),
                    _ => return Err(broken),
                }
            }
            PlannedPlane::Facing(f)
                if f.normal.is_fixed() && f.x.as_ref().is_none_or(|x| x.is_fixed()) =>
            {
                f.origin[0].clone() * n.x + f.origin[1].clone() * n.y + f.origin[2].clone() * n.z
            }
            _ => return Err(broken),
        };
        let distance = match face.selection() {
            FacePart::Start => start,
            FacePart::End => start + height.clone(),
            FacePart::Side { .. } if base.sizes().iter().all(|s| s.formula.is_fixed()) => {
                let plane = part
                    .sketches
                    .iter()
                    .find(|s| s.feature == plan.first.name)
                    .ok_or(broken)?
                    .plane;
                let feruscad_kernel::Surface::Flat { through, .. } = part.steps[row - 1]
                    .solid
                    .named_surface(face)
                    .map_err(|_| broken)?
                else {
                    return Err(broken);
                };
                start + Formula::mm((through - plane.origin()).dot(n))
            }
            _ => return Err(broken),
        };
        bind_along_normal(&mut rules, state.plane, &(distance + extra))?;
    }
    let profile = Profile {
        place: Placement::onto(state.plane),
        sketch: drawn,
        ellipse,
        bindings: rules,
    };
    Ok(Feature::Sweep {
        profile,
        action,
        bindings,
    })
}

fn checked(solid: &Solid) -> Option<brep::Surface> {
    // a recovered curve can differ from the rebuilt part, retry the actual facets
    [true, false]
        .into_iter()
        .filter_map(|recover| brep::surface(solid, recover).ok())
        .find(|s| read::matches_solid(s.text.as_bytes(), solid))
}

pub(crate) struct Report {
    pub(crate) losses: Vec<String>,
}

fn move_bindings(by: &PlannedTransform) -> Result<Bindings, Reason> {
    let mut bindings = Vec::new();
    match by {
        PlannedTransform::Translate(distances) => {
            for (axis, distance) in ["x", "y", "z"].into_iter().zip(distances) {
                bind(&mut bindings, format!("Placement.Base.{axis}"), distance)?;
            }
        }
        PlannedTransform::RotateAxis { angle, .. } if angle.is_fixed() => {}
        PlannedTransform::Compose(parts)
            if parts
                .iter()
                .all(|part| move_bindings(part).is_ok_and(|b| b.is_empty())) => {}
        _ => return Err("unsupported parametric rotation or compound move"),
    }
    Ok(bindings)
}

pub(crate) const WAVE_LOSS: &str =
    "Wave 2E body has no editable FreeCAD construction and requires a checked fixed solid";

// The public transfer summary uses WAVE_LOSS for the entire recipe.
// Keep the individual operations visible in the saved document too.
fn wave_report(plan: &crate::parametric::PlannedPart, objects: &mut Objects) -> Option<Report> {
    let wave = plan.wave2e_body()?;
    let shape = &wave.first;
    let mut describe = |key: &Key, kind: Option<&str>| {
        let Some(kind) = kind else {
            return WAVE_LOSS.to_owned();
        };
        let message = format!(
            "{} / {key} ({kind}) requires a checked fixed solid in FreeCAD.",
            plan.name
        );
        if !objects.comment.is_empty() {
            objects.comment.push(' ');
        }
        objects.comment.push_str(&message);
        message
    };
    let first = [
        shape.as_stock().is_some().then_some("stock"),
        shape.as_polyhedron().is_some().then_some("polyhedron"),
        shape.as_point_hull().is_some().then_some("point_hull"),
        shape.as_relief().is_some().then_some("relief"),
        shape.as_voxel_join().is_some().then_some("voxel_join"),
        shape.as_voxel_cut().is_some().then_some("voxel_cut"),
        shape.as_voxel_common().is_some().then_some("voxel_common"),
        shape.as_lattice().is_some().then_some("lattice"),
        shape.as_infill().is_some().then_some("infill"),
    ]
    .into_iter()
    .flatten()
    .next();
    let mut losses = vec![describe(&wave.name, first)];
    for (key, op) in &wave.then {
        let kind = [
            op.as_any_shell().is_some().then_some("any_shell"),
            op.as_any_hollow().is_some().then_some("any_hollow"),
            op.as_any_shell_around()
                .is_some()
                .then_some("any_shell_around"),
            op.as_any_offset().is_some().then_some("any_offset"),
            op.as_voxel_offset().is_some().then_some("voxel_offset"),
            op.as_voxel_shell().is_some().then_some("voxel_shell"),
            op.as_simplify().is_some().then_some("simplify"),
            op.as_fewer_triangles()
                .is_some()
                .then_some("fewer_triangles"),
            op.as_relief_cut().is_some().then_some("relief_cut"),
        ]
        .into_iter()
        .flatten()
        .next();
        losses.push(describe(key, kind));
    }
    Some(Report { losses })
}

struct Body {
    mirror: Option<solid::Mirror>,
    base: Option<brep::Surface>,
    editable: Vec<(Key, Feature, Option<brep::Surface>)>,
    report: Report,
}

impl Body {
    fn plan(
        plan: &PlannedBody,
        part: &RebuiltBody,
        parameters: &Parameters,
        mode: HistoryMode,
        retry: bool,
    ) -> Result<Self, OutputError> {
        let mut mirror = None;
        let mut editable = Vec::new();
        let mut losses = Vec::new();
        for row in 0..part.steps.len() {
            let (name, _) = plan
                .step(row)
                .ok_or_else(|| OutputError::History("missing feature".into()))?;
            let result = if row > 0
                && row == plan.then.len()
                && let Some(PlannedShapeOp::Mirror(on)) = plan.then[row - 1].work.shape_op()
            {
                match solid::mirror(on, parameters) {
                    Ok(m) => {
                        mirror = Some(m);
                        continue;
                    }
                    Err(reason) => Err(reason),
                }
            } else {
                feature(plan, part, row, losses.len(), parameters)
            };
            let mut cache = None;
            let result = result.and_then(|feature| {
                let ellipse = match &feature {
                    Feature::Sweep { profile, .. } => profile.ellipse.is_some(),
                    Feature::Part(native) => native.has_ellipse(),
                    _ => false,
                };
                if retry && ellipse {
                    return Err("ellipse fixed after native FreeCAD archive failed readback");
                }
                if ellipse
                    || (row == 0
                        && matches!(
                            &plan.first.work,
                            FirstWork::Shape(crate::parametric::PlannedShape::Advanced(_))
                        ))
                {
                    cache =
                        Some(checked(&part.steps[row].solid).ok_or(
                            "native feature cache failed boundary representation readback",
                        )?);
                } else if row + 1 == part.steps.len()
                    && parameters.choices().next().is_some()
                    && matches!(feature, Feature::Sweep { .. })
                {
                    // Snapshot the selected branch for offline readers. A missing
                    // cache must never demote an editable pad or pocket.
                    cache = checked(&part.steps[row].solid);
                }
                Ok(feature)
            });
            match result {
                Ok(f) => {
                    // Shape proved the dressing clear of intervening tools on the original pad
                    let at = if matches!(f, Feature::Dress { .. }) {
                        1
                    } else {
                        editable.len()
                    };
                    editable.insert(at, (name.clone(), f, cache));
                }
                Err(why) => {
                    if mode == HistoryMode::Strict {
                        return Err(OutputError::History(format!(
                            "{} / {name}: {why}",
                            plan.name
                        )));
                    }
                    losses.extend(editable.drain(..).map(|_| {
                        format!(
                            "broken dependency: included in fixed result of {name} because {why}"
                        )
                    }));
                    losses.push(why.into());
                }
            }
        }
        let mut base = None;
        if let Some(last) = losses.len().checked_sub(1) {
            base = checked(&part.steps[last].solid);
            if base.is_none() && (!editable.is_empty() || mirror.is_some()) {
                losses.extend(
                    editable
                        .drain(..)
                        .map(|_| "broken dependency: intermediate solid failed readback".into()),
                );
                if mirror.take().is_some() {
                    losses.push("mirror fixed because its source failed readback".into());
                }
                base = checked(&part.solid);
            }
            if base.is_none() {
                return Err(OutputError::History(format!(
                    "{}: final solid failed boundary representation readback",
                    plan.name
                )));
            }
        }
        Ok(Self {
            mirror,
            base,
            editable,
            report: Report { losses },
        })
    }

    /// What mates can know about the faces of the body
    fn source_of<'a>(&self, plan: Cow<'a, PlannedBody>, built: &'a RebuiltBody) -> Source<'a> {
        let first = self.report.losses.len();
        let is_native = matches!(self.editable.as_slice(), [(_, Feature::Part(_), _)]);
        let steps = if first == built.steps.len() || connector::is_still(&plan) {
            Steps::Still
        } else if is_native || self.mirror.is_some() {
            Steps::Opaque
        } else {
            Steps::Driven {
                plan: Box::new(plan),
                first,
            }
        };
        Source { built, steps }
    }

    fn emit(&self, objects: &mut Objects) -> Result<Id, OutputError> {
        let id = self.source(objects)?;
        let id = match &self.mirror {
            Some(mirror) => mirror.emit(id, objects),
            None => id,
        };
        objects.show(id);
        Ok(id)
    }

    fn source(&self, objects: &mut Objects) -> Result<Id, OutputError> {
        if let [(_, Feature::Part(native), cache)] = self.editable.as_slice() {
            let id = native.emit(objects);
            if let Some(s) = cache {
                objects.cache(id, s.clone());
            }
            return Ok(id);
        }
        let missing = || OutputError::History("no stock for the requested feature".into());
        if self.editable.is_empty() {
            let id = objects.add_hidden(Kind::Fixed(self.base.clone().ok_or_else(missing)?));
            return Ok(id);
        }
        let origin = objects.add_origin();
        let mut children = Vec::new();
        let mut tip = self
            .base
            .as_ref()
            .map(|s| objects.add_hidden(Kind::Base(s.clone())));
        children.extend(tip);
        let seams = if self.base.is_some() {
            Seams::Kept
        } else {
            Seams::Merged
        };
        let mut place = Placement::STILL;
        let mut placement_bindings = Vec::new();
        for (name, feature, cache) in &self.editable {
            let (kind, bindings) = match feature {
                Feature::Part(_) => return Err(missing()),
                Feature::Move {
                    place: by,
                    bindings,
                } => {
                    place = *by;
                    placement_bindings = bindings.clone();
                    continue;
                }
                Feature::Sweep {
                    profile,
                    action,
                    bindings,
                } => {
                    let sketch = profile.emit(objects);
                    children.push(sketch);
                    let kind = match action {
                        Action::Pad(length) => Kind::Pad {
                            seams,
                            sketch,
                            on: tip,
                            length: *length,
                        },
                        Action::Pocket(depth) => Kind::Pocket {
                            seams,
                            sketch,
                            on: tip.ok_or_else(missing)?,
                            depth: *depth,
                        },
                    };
                    (kind, bindings)
                }
                Feature::Dress {
                    edges,
                    finish,
                    bindings,
                } => (
                    Kind::Dressed {
                        on: tip.ok_or_else(missing)?,
                        edges: edges.clone(),
                        finish: *finish,
                    },
                    bindings,
                ),
            };
            let id = objects.add_hidden(kind);
            if let Some(s) = cache {
                objects.cache(id, s.clone());
            }
            objects.name(id, name.to_string());
            objects.bind(id, bindings.clone());
            children.push(id);
            tip = Some(id);
        }
        let tip = tip.ok_or_else(missing)?;
        objects.show(tip);
        let id = objects.add_placed(
            Kind::Body {
                origin,
                children,
                tip,
            },
            place,
        );
        objects.bind(id, placement_bindings);
        Ok(id)
    }
}

pub(crate) fn editable(
    built: &Rebuilt,
    assembly: &FcstdModel,
    keys: &HashMap<PartName, Key>,
    scope: ConstructionScope,
    mode: HistoryMode,
) -> Result<FcstdFile, OutputError> {
    let model = built.model();
    let mut planner = Planner::default();
    variables(&mut planner.objects, built)?;
    let mut definitions = HashMap::with_capacity(built.parts().len());
    for occurrence in built.placed() {
        let plan = &model.parts()[occurrence.part];
        let part = &built.parts()[occurrence.part];
        if definitions
            .insert(&plan.name, (plan, part, occurrence.place))
            .is_some()
        {
            return Err(OutputError::History(format!(
                "{}: multiple occurrences",
                plan.name
            )));
        }
    }
    if built.parts().len() != definitions.len() || assembly.parts.len() != definitions.len() {
        return Err(OutputError::History(
            "expected one occurrence per verified part".into(),
        ));
    }
    let mut verified = HashMap::new();
    for part in &assembly.parts {
        let label = &part.name;
        let (plan, rebuilt, place) = keys
            .get(label)
            .and_then(|key| definitions.remove(key))
            .ok_or_else(|| {
                OutputError::History(format!("{label}: no unique rebuilt definition"))
            })?;
        if part.bodies.len() != plan.body_count() {
            return Err(OutputError::History(format!("{label}: body count differs")));
        }
        for own in &part.bodies {
            // A single body may have a display label unrelated to its key.
            let name = own.name.to_string();
            let pair = plan
                .bodies()
                .zip(rebuilt.bodies())
                .find(|(body, _)| plan.body_count() == 1 || body.name.as_str() == name)
                .ok_or_else(|| {
                    OutputError::History(format!("{label}: unknown body {}", own.name))
                })?;
            if verified.insert((label, &own.name), (pair, place)).is_some() {
                return Err(OutputError::History(format!(
                    "{label}: duplicate body {}",
                    own.name
                )));
            }
        }
    }
    let mut sources = HashMap::new();
    let assembled = assemble(assembly, &mut planner, |planner, part, own| {
        let label = &part.name;
        let ((body_plan, body_rebuilt), place) = verified[&(label, &own.name)];
        let place_matches = match scope {
            ConstructionScope::Assembly => place == part.place,
            ConstructionScope::Definition => part.place == Placement::STILL,
        };
        if !place_matches || !body_rebuilt.matches_solid(own.solid) {
            return Err(OutputError::History(format!(
                "{label}: rebuilt placement or geometry differs from the verified body"
            )));
        }
        if matches!(own.paint, FcstdPaint::Faces { .. }) {
            return Err(OutputError::History(format!(
                "{label}: individual face colors would be lost"
            )));
        }
        let extrusions = body_plan.extrusion_plan(model.parameters(), body_rebuilt);
        let body = Body::plan(
            &extrusions,
            body_rebuilt,
            model.parameters(),
            HistoryMode::Strict,
            false,
        )?;
        if part.bodies.len() == 1 {
            let row = row_of(built, label, keys)?;
            sources.insert(
                built.placed()[row].part,
                body.source_of(extrusions, body_rebuilt),
            );
        }
        let first = planner.objects.len();
        let root = body.emit(&mut planner.objects)?;
        Ok(planner.planned(own, first, root, Vec::new()))
    })?;
    let report = match scope {
        ConstructionScope::Definition => {
            assembled.enclose(assembly, &mut planner);
            FcstdAssemblyReport {
                fixed_placements: assembly.parts.iter().map(|own| own.name.clone()).collect(),
                ..FcstdAssemblyReport::default()
            }
        }
        ConstructionScope::Assembly => {
            let rows = assembly.parts.iter();
            let rows = rows.map(|part| row_of(built, &part.name, keys));
            let rows = rows.collect::<Result<Vec<_>, _>>()?;
            let relating = Relating {
                built,
                mode,
                sources,
            };
            let parts: Vec<(usize, &Grouped)> = rows.into_iter().zip(&assembled.parts).collect();
            let related = relating.relate(&assembly.name.to_string(), &parts, &mut planner)?;
            if related.assembly.is_none() {
                assembled.enclose(assembly, &mut planner);
            }
            related.report
        }
    };
    let file = FcstdFile {
        bytes: archive(&assembly.name, &planner)?,
        bodies: assembled.bodies,
        assembly: report,
    };
    check_history(&file.bytes, &planner.objects)?;
    Ok(file)
}

/// The row of the only place of a verified part
fn row_of(
    built: &Rebuilt,
    label: &PartName,
    keys: &HashMap<PartName, Key>,
) -> Result<usize, OutputError> {
    let key = keys.get(label);
    let is_own = |own: &PlacedPart| Some(&built.model().parts()[own.part].name) == key;
    let row = built.placed().iter().position(is_own);
    row.ok_or_else(|| OutputError::History(format!("{label}: no unique rebuilt definition")))
}

fn check_history(bytes: &[u8], objects: &Objects) -> Result<(), OutputError> {
    read::check_authored(bytes, objects)
        .map_err(|e| OutputError::History(format!("FreeCAD history readback failed: {e}")))
}

pub(crate) type PartReports = Vec<Option<Vec<Report>>>;

/// A finished document with what became of each part and of what holds them
pub(crate) struct Written {
    pub(crate) bytes: Vec<u8>,
    pub(crate) parts: PartReports,
    pub(crate) assembly: FcstdAssemblyReport,
}

pub(crate) fn write(built: &Rebuilt, mode: HistoryMode) -> Result<Written, OutputError> {
    write_archive(built, mode, false)
}

fn write_archive(built: &Rebuilt, mode: HistoryMode, retry: bool) -> Result<Written, OutputError> {
    let model = built.model();
    let mut planner = Planner::default();
    variables(&mut planner.objects, built)?;
    let mut reports = Vec::new();
    let mut sources = HashMap::new();
    let mut grouped = Vec::with_capacity(built.placed().len());
    for (row, (plan, part)) in model.parts().iter().zip(built.parts()).enumerate() {
        let places = built.placed().iter().enumerate();
        let mut places = places.filter(|(_, own)| own.part == row).peekable();
        if places.peek().is_none() {
            if mode == HistoryMode::Strict {
                return Err(OutputError::History(format!(
                    "{} has no occurrence",
                    plan.name
                )));
            }
            reports.push(None);
            continue;
        }
        let mut planned_bodies = Vec::with_capacity(plan.body_count());
        if let Some(report) = wave_report(plan, &mut planner.objects) {
            let body = part.single_body().ok_or_else(|| {
                OutputError::History(format!("{}: expected one rebuilt Wave 2E body", plan.name))
            })?;
            let surface = checked(&body.solid).ok_or_else(|| {
                OutputError::History(format!(
                    "{}: final solid failed boundary representation readback",
                    plan.name
                ))
            })?;
            let steps = Steps::Still;
            sources.insert(row, Source { built: body, steps });
            planned_bodies.push((
                &plan.name,
                Body {
                    base: Some(surface),
                    mirror: None,
                    editable: Vec::new(),
                    report,
                },
            ));
        }
        for (body_plan, body_rebuilt) in plan.bodies().zip(part.bodies()) {
            let extrusions = body_plan.extrusion_plan(model.parameters(), body_rebuilt);
            let planned = Body::plan(&extrusions, body_rebuilt, model.parameters(), mode, retry)?;
            if !plan.is_multi_body() {
                sources.insert(row, planned.source_of(extrusions, body_rebuilt));
            }
            planned_bodies.push((&body_plan.name, planned));
        }
        for (placed, place) in places {
            let mut body_ids = Vec::with_capacity(planned_bodies.len());
            let mut roots = Vec::with_capacity(planned_bodies.len());
            for (body_name, body) in &planned_bodies {
                let first = planner.objects.len();
                let id = body.emit(&mut planner.objects)?;
                planner.objects.name(id, body_name.to_string());
                body_ids.extend(planner.members(first, id));
                roots.push(id);
            }
            let group = planner.group(place.name.to_string(), place.place, body_ids);
            grouped.push((placed, Grouped { group, roots }));
        }
        reports.push(Some(
            planned_bodies.into_iter().map(|(_, b)| b.report).collect(),
        ));
    }
    if built.placed().is_empty() {
        return Err(super::FcstdWriteError::Empty.into());
    }
    let relating = Relating {
        built,
        mode,
        sources,
    };
    let parts: Vec<(usize, &Grouped)> = grouped.iter().map(|(row, own)| (*row, own)).collect();
    let related = relating.relate(model.name().as_str(), &parts, &mut planner)?;
    let bytes = archive(&model.name().as_str().parse()?, &planner)?;
    if let Err(error) = check_history(&bytes, &planner.objects) {
        if mode == HistoryMode::AllowFixed
            && !retry
            && planner.objects.all().any(|(_, o)| {
                matches!(
                    o.kind,
                    Kind::Sketch {
                        ellipse: Some(_),
                        ..
                    }
                )
            })
        {
            return write_archive(built, mode, true);
        }
        return Err(error);
    }
    Ok(Written {
        bytes,
        parts: reports,
        assembly: related.report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fcstd::joint::{Connector, Joint, Relation};
    use crate::fcstd::object::Seams;
    use crate::history::PrimitiveKind;
    use crate::history::sketch::Sketched;
    use feruscad_kernel::{Drawing, Loop, Placement, Profile, v2, v3};
    use std::io::{Cursor, Read, Write};
    use zip::write::SimpleFileOptions;
    use zip::{ZipArchive, ZipWriter};

    fn replace_document_xml(bytes: &[u8], mutate: impl FnOnce(String) -> String) -> Vec<u8> {
        let mut reader = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        let mut mutate = Some(mutate);
        for i in 0..reader.len() {
            let mut entry = reader.by_index(i).unwrap();
            let name = entry.name().unwrap().into_owned();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            if name == "Document.xml" {
                let text = String::from_utf8(data).unwrap();
                let mutated = mutate.take().expect("Document.xml appears once")(text);
                data = mutated.into_bytes();
            }
            out.start_file(name, options).unwrap();
            out.write_all(&data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn ellipse_readback_checks_dimensions_and_orientation() {
        let drawing = Drawing::from(Profile::new(Loop::ellipse(6., 3.).unwrap()).unwrap());
        let mut planner = Planner::default();
        planner.objects.add_hidden(Kind::Sketch {
            drawn: Sketched::geometry(&drawing).unwrap(),
            rides: None,
            ellipse: Some(crate::fcstd::object::Ellipse {
                center: v2(0., 0.),
                major: 6.,
                minor: 3.,
                vertical: false,
            }),
        });
        let bytes = archive(&"oval".parse().unwrap(), &planner).unwrap();
        read::check_authored(&bytes, &planner.objects).unwrap();
        for attr in [
            "MajorRadius",
            "MinorRadius",
            "CenterX",
            "CenterY",
            "AngleXU",
        ] {
            let broken = replace_document_xml(&bytes, |text| {
                text.replacen(&format!(r#"{attr}=""#), &format!(r#"{attr}="9"#), 1)
            });
            assert!(
                read::check_authored(&broken, &planner.objects).is_err(),
                "{attr}"
            );
        }
    }

    #[test]
    fn check_authored_rejects_corrupted_variables_expressions_constraints_and_objects() {
        let drawing = Drawing::from(
            Profile::new(
                Loop::polygon(&[v2(0., 0.), v2(20., 0.), v2(20., 10.), v2(0., 10.)]).unwrap(),
            )
            .unwrap(),
        );
        let drawn = Sketched::of(&drawing).unwrap();
        let rule_count = drawn.rules.len();
        assert!(rule_count > 0);

        let mut planner = Planner::default();
        let vars = planner
            .objects
            .add_hidden(Kind::Variables(vec![("p_thick".into(), 5.0)]));
        planner
            .objects
            .bind(vars, vec![("p_half".into(), "(p_thick / 2)".into())]);
        let sketch_id = planner.objects.add_hidden(Kind::Sketch {
            drawn,
            ellipse: None,
            rides: None,
        });
        planner.objects.bind(
            sketch_id,
            vec![(
                "Constraints[0]".into(),
                "(Parameters.p_thick) * 1 mm".into(),
            )],
        );
        planner.objects.name(sketch_id, "PlateSketch".into());
        let pad_id = planner.objects.add_hidden(Kind::Pad {
            seams: Seams::Merged,
            sketch: sketch_id,
            on: None,
            length: 5.0,
        });
        planner.objects.bind(
            pad_id,
            vec![("Length".into(), "(Parameters.p_thick) * 1 mm".into())],
        );
        planner.objects.name(pad_id, "PlatePad".into());

        let name: PartName = "plate".parse().unwrap();
        let bytes = archive(&name, &planner).unwrap();
        read::check_authored(&bytes, &planner.objects).expect("uncorrupted document passes");

        let count_before = format!(r#"<ConstraintList count="{rule_count}">"#);
        let count_after = format!(r#"<ConstraintList count="{}">"#, rule_count - 1);
        let cases: &[(&str, &str, &str)] = &[
            (
                "variable value",
                r#"<Float value="5"/>"#,
                r#"<Float value="6"/>"#,
            ),
            (
                "expression formula",
                r#"expression="(Parameters.p_thick) * 1 mm""#,
                r#"expression="(Parameters.p_thick) * 2 mm""#,
            ),
            ("expression path", r#"path=".Length""#, r#"path=".Length2""#),
            ("constraint count", &count_before, &count_after),
            (
                "object label",
                r#"<String value="PlatePad"/>"#,
                r#"<String value="WrongPad"/>"#,
            ),
            (
                "object type",
                r#"type="PartDesign::Pad""#,
                r#"type="PartDesign::Pocket""#,
            ),
            (
                "missing object",
                r#"<Object type="PartDesign::Pad" name="Pad" id="3" Touched="1"/>"#,
                "",
            ),
        ];

        for &(case, before, after) in cases {
            let broken = replace_document_xml(&bytes, |xml| {
                assert!(
                    xml.contains(before),
                    "{case}: needle `{before}` missing in XML"
                );
                xml.replacen(before, after, 1)
            });
            assert!(
                read::check_authored(&broken, &planner.objects).is_err(),
                "check_authored unexpectedly accepted corrupted {case}"
            );
        }
    }

    /// Two parts in an assembly: a grounded one, and one that a formula keeps away from it
    fn joined() -> Planner {
        let mut planner = Planner::default();
        planner
            .objects
            .add_hidden(Kind::Variables(vec![("p_gap".into(), 3.0)]));
        let place = Placement::shift(v3(1., 2., 3.)).unwrap();
        let paths = ["base", "lid"].map(|name| {
            let block = Kind::Primitive(PrimitiveKind::Block {
                size: v3(4., 5., 6.),
            });
            let body = planner.objects.add_placed(block, Placement::STILL);
            [planner.group(name.into(), place, vec![body]), body]
        });
        let [base, lid] = paths;
        let assembly = planner.assembly("pair".into(), vec![base[0], lid[0]]);
        let ground = planner.objects.add_placed(Kind::Ground(base[0]), place);
        let connector = |path, height| Connector {
            path,
            place: Placement::shift(v3(0., 0., height)).unwrap(),
        };
        let joint = planner.objects.add_hidden(Kind::Joint(Joint {
            assembly,
            relation: Relation::Distance(3.),
            connectors: Box::new([connector(base, 6.), connector(lid, 7.)]),
        }));
        let formula = "(Parameters.p_gap) * 1 mm".to_owned();
        planner
            .objects
            .bind(joint, vec![("Distance".into(), formula)]);
        let members = vec![ground, joint];
        let folder = planner
            .objects
            .add_hidden(Kind::JointGroup(members.clone()));
        planner
            .objects
            .enclose(assembly, [folder].into_iter().chain(members));
        planner
    }

    #[test]
    fn check_authored_rejects_joints_that_changed() {
        let planner = joined();
        let bytes = archive(&"pair".parse().unwrap(), &planner).unwrap();
        read::check_authored(&bytes, &planner.objects).expect("the joints read back");
        // the first occurrence after each heading changes
        let cases = [
            ("Activated", r#"value="true""#, r#"value="false""#),
            (
                "JointType",
                r#"<Integer value="5""#,
                r#"<Integer value="6""#,
            ),
            ("JointType", r#"value="Screw""#, r#"value="Bolt""#),
            ("Distance", r#"value="3""#, r#"value="4""#),
            ("Distance", "PropertyLength", "PropertyFloat"),
            ("Detach1", r#"value="true""#, r#"value="false""#),
            ("Offset2", r#"Pz="0""#, r#"Pz="1""#),
            ("Placement1", r#"Pz="6""#, r#"Pz="5""#),
            ("Placement2", r#"Pz="7""#, r#"Pz="8""#),
            ("Reference1", r#"name="Assembly""#, r#"name="Part""#),
            ("Reference1", r#""Part."#, r#""Part001."#),
            ("Reference2", r#""Part001."#, r#""Part."#),
            (
                "Reference2",
                r#"type="App::PropertyXLinkSubHidden""#,
                r#"type="App::PropertyLink""#,
            ),
            ("ObjectToGround", r#"value="Part""#, r#"value="Part001""#),
            ("ObjectToGround", r#"Pz="3""#, r#"Pz="0""#),
            (
                "ObjectToGround",
                r#"class="GroundedJoint""#,
                r#"class="Joint""#,
            ),
            ("JointType", r#"class="Joint""#, r#"class="Other""#),
            ("JointType", r#"path=".Distance""#, r#"path=".Angle""#),
            ("JointType", "Parameters.p_gap", "Parameters.p_other"),
        ];
        for (heading, before, after) in cases {
            let broken = replace_document_xml(&bytes, |xml| {
                let start = xml
                    .find(&format!(r#"<Property name="{heading}""#))
                    .unwrap_or_else(|| panic!("no {heading}"));
                let (head, tail) = xml.split_at(start);
                assert!(tail.contains(before), "{heading}: no {before}");
                format!("{head}{}", tail.replacen(before, after, 1))
            });
            assert!(
                read::check_authored(&broken, &planner.objects).is_err(),
                "{heading}: {before} became {after}"
            );
        }
        for lost in [
            r#"<Link value="Joint"/>"#,
            r#"<Link value="GroundedJoint"/>"#,
        ] {
            let broken = replace_document_xml(&bytes, |xml| {
                let start = xml.rfind(lost).unwrap();
                format!("{}{}", &xml[..start], &xml[start + lost.len()..])
            });
            assert!(
                read::check_authored(&broken, &planner.objects).is_err(),
                "{lost}"
            );
        }
    }
}
