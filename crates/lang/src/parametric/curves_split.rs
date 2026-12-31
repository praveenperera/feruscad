//! Curved outlines, composite wires, tool lists, split seams and piece counts.
use super::{
    BTreeMap, Binary, Block, Expr, ExprKind, Formula, IntentKind, Key, Kind, Lower, Node,
    PlannedDirection, Resolved, Span, Value, bare, choices::accepts, key, printer::Rule,
    provenance::Switches, solid::FeatureNames,
};
use crate::syntax::{Arm, For, Name, PatternKind, Target};
use feruscad::{Dovetails, Length, Pins};
use feruscad_files::parametric::{
    CompositeWire, ControlRings, CurvedOutline, CurvedSolid, FitClass, FormulaExpr, FormulaOp,
    ListBoolean, MAX_SURFACE_DEPTH, Operand, Parameters, PathStroke, Picked, PlannedJoint,
    PlannedPart, PlannedPlane, PlannedSeam, PlannedSeams, PlannedSplit, SeamJoint, SeamSpan,
    StationChange, StationSweep, StationWall, SurfaceFinish, SurfaceSolid, SweepOutline,
    SweepStation, ToolList, Wave2EBody, WireLoft, WireSection, WireStroke,
};

/// Slots that a split part has before the ones it shares with other parts
const SPLIT_SHIFT: usize = 2;
const MOST_REACH: usize = 10;

fn arg(value: Value) -> Option<Resolved> {
    Some(Resolved {
        written: value.span,
        value,
    })
}

fn is_named(pattern: &PatternKind, label: &str) -> bool {
    matches!(pattern, PatternKind::Case { case, .. } if case.text.as_ref() == label)
}

/// Whether an arm only hands an error on, so that a model with a result never takes it
fn only_fails(e: &Expr) -> bool {
    match &bare(e).kind {
        ExprKind::Return(Some(value)) => only_fails(value),
        ExprKind::Call { name, .. } => name.text.as_ref() == "Err",
        ExprKind::Match { arms, .. } => arms.iter().all(|arm| only_fails(&arm.value)),
        ExprKind::Block(block) => block.result.as_deref().is_some_and(only_fails),
        _ => false,
    }
}

/// The name that takes the value of an `Ok`, and what follows from it
fn success(arms: &[Arm]) -> Option<(&Name, &Expr)> {
    let mut found = None;
    for arm in arms {
        if is_named(&arm.pattern.kind, "Ok") {
            let PatternKind::Case { parts, .. } = &arm.pattern.kind else {
                return None;
            };
            let [part] = parts.as_slice() else {
                return None;
            };
            let PatternKind::Name(name) = &part.pattern.kind else {
                return None;
            };
            if found.replace((name, &arm.value)).is_some() {
                return None;
            }
        } else if !is_named(&arm.pattern.kind, "Err") || !only_fails(&arm.value) {
            return None;
        }
    }
    found
}

/// The arm for a case that the model names itself
pub(super) fn known_arm<'a>(value: &Node, arms: &'a [Arm]) -> Option<&'a Expr> {
    fn names_cases(pattern: &PatternKind) -> bool {
        match pattern {
            PatternKind::Case { .. } => true,
            PatternKind::Either(all) => all.iter().any(|one| names_cases(&one.kind)),
            _ => false,
        }
    }
    let Kind::Text(label) = &value.kind else {
        return None;
    };
    // the letters of a text have arms of their own
    if !arms.iter().any(|arm| names_cases(&arm.pattern.kind)) {
        return None;
    }
    let arm = arms.iter().find(|arm| accepts(&arm.pattern, label))?;
    Some(&arm.value)
}

/// A place along a wire as a share of its length, which no formula gives
///
/// The call holds a share, a run in millimetres, and the wire
struct Along {
    share: Formula,
    run: Formula,
    wire: Resolved,
}

fn along(node: &Node) -> Option<Along> {
    if node.call() != "along" {
        return None;
    }
    Some(Along {
        share: node.arg(0)?.scalar()?,
        run: node.arg(1)?.length()?,
        wire: node.argument(2)?.clone(),
    })
}

fn is_wire(node: &Node) -> bool {
    matches!(
        node.call(),
        "joined_wires" | "wire" | "wire_through" | "wire_arc" | "wire_tangent_arc"
    )
}

impl Node {
    /// Whether it follows from the length of a wire, which only a rebuild measures
    pub(super) fn is_along_wire(&self) -> bool {
        self.call() == "along" || self.call() == "length" && self.arg(0).is_some_and(is_wire)
    }

    fn outline(&self) -> Option<CurvedOutline> {
        let mut pen = self;
        if pen.call() == "close" {
            pen = pen.arg(0)?;
        }
        let mut strokes = vec![];
        while pen.call() != "path" {
            strokes.push(match pen.call() {
                "line" | "line_to" => PathStroke::Line(pen.arg(1)?.coords()?),
                "arc" | "arc_to" => PathStroke::Arc {
                    through: pen.arg(1)?.coords()?,
                    to: pen.arg(2)?.coords()?,
                },
                "tangent_arc" => PathStroke::TangentArc(pen.arg(1)?.coords()?),
                "curve" => PathStroke::Curve {
                    leave: pen.arg(1)?.coords()?,
                    arrive: pen.arg(2)?.coords()?,
                    to: pen.arg(3)?.coords()?,
                },
                "round" => PathStroke::Round(pen.arg(1)?.length()?),
                _ => return None,
            });
            pen = pen.arg(0)?;
        }
        strokes.reverse();
        CurvedOutline::new(pen.arg(0)?.coords()?, strokes).ok()
    }

    fn wire_strokes(&self) -> Option<CompositeWire> {
        let all = match self.call() {
            "joined_wires" => self.arg(0)?.items()?.iter().map(AsRef::as_ref).collect(),
            _ => vec![self],
        };
        let strokes = all
            .into_iter()
            .map(|wire| {
                Some(match wire.call() {
                    "wire_arc" => WireStroke::Arc([
                        wire.arg(0)?.coords()?,
                        wire.arg(1)?.coords()?,
                        wire.arg(2)?.coords()?,
                    ]),
                    "wire_tangent_arc" => WireStroke::TangentArc {
                        from: wire.arg(0)?.coords()?,
                        leave: wire.arg(1)?.direction()?,
                        to: wire.arg(2)?.coords()?,
                    },
                    _ => match wire.wire_section()? {
                        WireSection::Lines(points) => WireStroke::Lines(points),
                        WireSection::Through(points) => WireStroke::Through(points),
                    },
                })
            })
            .collect::<Option<_>>()?;
        CompositeWire::new(strokes).ok()
    }

    fn station_sweep(&self) -> Option<StationSweep> {
        let path = self.arg(1)?;
        // the frame, the twist and the size have no field
        if self.arg(3).is_some() || self.arg(5).is_some() || self.arg(6).is_some() || self.extra(8)
        {
            return None;
        }
        let stations = self
            .arg(0)?
            .items()?
            .iter()
            .map(|stop| {
                if stop.call() != "drawing_at" {
                    return None;
                }
                let at = stop.arg(0)?;
                let (share, run) = match along(at) {
                    Some(own) if own.wire.value.site() == path.site() => (own.share, own.run),
                    Some(_) => return None,
                    None => (at.scalar()?, Formula::mm(0.)),
                };
                let drawing = stop.arg(1)?;
                let outline = match drawing.outline() {
                    Some(curved) => SweepOutline::Curved(curved),
                    None => SweepOutline::Sketch(drawing.profile_sketch()?),
                };
                Some(SweepStation {
                    share,
                    run,
                    outline,
                })
            })
            .collect::<Option<_>>()?;
        let mut sweep = StationSweep::new(stations, path.wire_strokes()?).ok()?;
        if let Some(change) = self.arg(2) {
            sweep.change = match change.call() {
                "Smooth" => StationChange::Smooth(match change.arg(0) {
                    Some(bulge) => Some(bulge.length()?),
                    None => None,
                }),
                "Straight" => StationChange::Straight,
                "Eased" => StationChange::Eased,
                _ => return None,
            };
        }
        sweep.up = match self.arg(4) {
            Some(up) => Some(up.direction()?),
            None => None,
        };
        if let Some(wall) = self.arg(7) {
            sweep.wall = match wall.call() {
                "Solid" => StationWall::Solid,
                "Inside" => StationWall::Inside(wall.arg(0)?.length()?),
                "Outside" => StationWall::Outside(wall.arg(0)?.length()?),
                _ => return None,
            };
        }
        Some(sweep)
    }

    fn control_rings(&self) -> Option<ControlRings> {
        let degree = |i| u8::try_from(self.arg(i)?.integer()?).ok();
        if self.arg(3).is_some()
            || self.arg(4)?.call() != "Ring"
            || self.arg(5).is_some_and(|ends| ends.call() != "Open")
            || self.extra(6)
        {
            return None;
        }
        let rows = self
            .arg(0)?
            .items()?
            .iter()
            .map(|row| row.items()?.iter().map(|p| p.coords()).collect())
            .collect::<Option<_>>()?;
        ControlRings::new(rows, degree(1)?, degree(2)?).ok()
    }

    /// The tools of one list, from nested booleans that `boolean_list` made
    ///
    /// Only that function writes a call where its first argument is written
    fn listed_tools(&self) -> Option<(ListBoolean, &Node, Vec<&Node>)> {
        let op = match self.call() {
            "cut" => ListBoolean::Cut,
            "join" => ListBoolean::Join,
            _ => return None,
        };
        let mut base = self;
        let mut tools = vec![];
        loop {
            tools.push(base.arg(1)?);
            let below = base.argument(0)?;
            let is_listed = below.value.call() == self.call()
                && below.value.span == self.span
                && below.written == self.span;
            base = &below.value;
            if !is_listed {
                break;
            }
        }
        tools.reverse();
        (tools.len() > 1).then_some((op, base, tools))
    }

    /// The solids that no other recipe describes
    pub(super) fn curved_solid(
        &self,
        depth: usize,
        names: &mut FeatureNames,
    ) -> Option<CurvedSolid> {
        if let Some((op, base, tools)) = self.listed_tools() {
            let base = base.surface_expr(depth, names)?;
            let tools = tools
                .into_iter()
                .map(|tool| tool.surface_expr(depth, names))
                .collect::<Option<_>>()?;
            return Some(CurvedSolid::Tools(Box::new(
                ToolList::new(base, op, tools).ok()?,
            )));
        }
        Some(match self.call() {
            "revolve" if !self.extra(4) => {
                let (on, axis_origin, axis_dir, angle) = self.revolve_frame()?;
                CurvedSolid::Revolve {
                    on,
                    outline: self.arg(0)?.outline()?,
                    axis_origin,
                    axis_dir,
                    angle,
                }
            }
            "extrude" if !self.extra(3) => CurvedSolid::Extrude {
                on: match self.arg(2) {
                    Some(on) => on.plane()?,
                    None => PlannedPlane::xy(),
                },
                outline: self.arg(0)?.outline()?,
                height: self.arg(1)?.length()?,
            },
            "sweep_between" => CurvedSolid::Sweep(Box::new(self.station_sweep()?)),
            "filled" if !self.extra(1) => {
                let surface = self.arg(0)?;
                match surface.call() {
                    "loft" if !surface.extra(1) => {
                        let wires = surface.arg(0)?.items()?.iter();
                        let wires = wires.map(|w| w.wire_strokes()).collect::<Option<_>>()?;
                        CurvedSolid::Loft(WireLoft::new(wires).ok()?)
                    }
                    "surface_from_controls" => CurvedSolid::Controls(surface.control_rings()?),
                    _ => return None,
                }
            }
            "thread_ridge" if !self.extra(8) => {
                let optional = |i| match self.arg(i) {
                    Some(size) => Some(Some(size.length()?)),
                    None => Some(None),
                };
                CurvedSolid::Ridge {
                    radius: self.arg(0)?.length()?,
                    pitch: self.arg(1)?.length()?,
                    height: self.arg(2)?.length()?,
                    depth: optional(3)?,
                    half_width: optional(4)?,
                    crest: optional(5)?.unwrap_or_else(|| Formula::mm(0.)),
                    is_left: match self.arg(6).map(Node::call) {
                        None | Some("Right") => false,
                        Some("Left") => true,
                        Some(_) => return None,
                    },
                    is_inward: match self.arg(7) {
                        Some(inward) => inward.truth()?,
                        None => false,
                    },
                }
            }
            "fillet" | "round" | "chamfer" if !self.extra(3) => {
                let found = self.arg(1)?;
                let edges = found.arg(0)?;
                if found.call() != "within" || edges.call() != "edges" || edges.extra(0) {
                    return None;
                }
                CurvedSolid::FinishWithin {
                    base: Box::new(self.arg(0)?.surface_expr(depth, names)?),
                    corners: [found.arg(1)?.coords()?, found.arg(2)?.coords()?],
                    finish: match self.call() {
                        "chamfer" => SurfaceFinish::Chamfer,
                        _ => SurfaceFinish::Fillet,
                    },
                    size: self.arg(2)?.length()?,
                }
            }
            _ => return None,
        })
    }

    pub(super) fn is_joint(&self) -> bool {
        matches!(self.call(), "Pins" | "Dovetails") || self.call() == "Flat" && !self.extra(0)
    }

    /// A prism whose drawing is turned in its plane, which is the same as a turned plane
    pub(super) fn turned_prism(&self) -> Option<Operand> {
        if self.call() != "extrude" || self.extra(3) {
            return None;
        }
        let zero = || Formula::mm(0.);
        let (mut angle, mut shift) = (Formula::degrees(0.), [zero(), zero()]);
        let mut drawing = self.arg(0)?;
        loop {
            match drawing.call() {
                "drawing" => {}
                "turned" => angle = angle + drawing.arg(1)?.scalar()?,
                "moved" => {
                    let [x, y] = drawing.arg(1)?.coords::<2>()?;
                    let (sin, cos) = (angle.clone().sin(), angle.clone().cos());
                    let [dx, dy] = shift;
                    shift = [
                        dx + x.clone() * cos.clone() - y.clone() * sin.clone(),
                        dy + x * sin + y * cos,
                    ];
                }
                _ => break,
            }
            drawing = drawing.arg(0)?;
        }
        let on = match self.arg(2) {
            Some(on) => on.plane()?,
            None => PlannedPlane::xy(),
        };
        let (mut origin, normal, x) = super::sketch::plane_parts(on);
        let [i, j, _] = super::shapes::sketch_axes(&normal).filter(|_| x.is_none())?;
        let [dx, dy] = shift;
        origin[i] = origin[i].clone() + dx;
        origin[j] = origin[j].clone() + dy;
        let mut along = [zero(), zero(), zero()];
        along[i] = Formula::mm(1.) * angle.clone().cos();
        along[j] = Formula::mm(1.) * angle.sin();
        Some(Operand::Prism {
            on: PlannedPlane::facing(origin, normal).with_x(PlannedDirection::Vector(along)),
            sketch: drawing.profile_sketch()?,
            height: self.arg(1)?.length()?,
        })
    }

    fn joint(&self) -> Option<PlannedJoint> {
        let gap = |i, usual| {
            let Some(gap) = self.arg(i) else {
                return Some(usual);
            };
            Some(match gap.call() {
                "Press" => FitClass::Press,
                "Snug" => FitClass::Snug,
                "Sliding" => FitClass::Sliding,
                "Loose" => FitClass::Loose,
                _ => return None,
            })
        };
        let size = |i, usual: Length| match self.arg(i) {
            Some(size) => size.length(),
            None => Some(Formula::mm(usual.in_mm())),
        };
        let count = |i, usual: usize| match self.arg(i) {
            Some(count) => count.scalar(),
            None => Some(Formula::number(usual as f64)),
        };
        let is_on = |i| match self.arg(i) {
            Some(own) => own.truth(),
            None => Some(false),
        };
        Some(match self.call() {
            "Flat" if !self.extra(0) => SeamJoint::Flat,
            "Pins" if !self.extra(7) => {
                let usual = Pins::default();
                SeamJoint::Pins {
                    diameter: size(0, usual.diameter)?,
                    depth: size(1, usual.depth)?,
                    count: count(2, usual.count)?,
                    wall: size(3, usual.wall)?,
                    gap: gap(4, FitClass::Snug)?,
                    upright_holes: is_on(5)?,
                    fixed: is_on(6)?,
                }
            }
            "Dovetails" if !self.extra(6) => {
                let usual = Dovetails::along(feruscad::Direction::Z);
                SeamJoint::Dovetails {
                    slide: self.arg(0)?.direction()?,
                    width: size(1, usual.width)?,
                    depth: size(2, usual.depth)?,
                    count: count(3, usual.count)?,
                    wall: size(4, usual.wall)?,
                    gap: gap(5, FitClass::Snug)?,
                }
            }
            _ => return None,
        })
    }

    fn picked<T>(&self, read: impl Fn(Option<&Node>) -> Option<T>) -> Option<Picked<T>> {
        let Kind::Call("chosen", args) = &self.kind else {
            return Some(Picked::always(read(Some(self))?));
        };
        let options = 1..args.len();
        let options = options.map(|i| read(self.arg(i))).collect::<Option<_>>()?;
        Picked::new(self.arg(0)?.scalar()?, options).ok()
    }

    fn planned_seams(&self) -> Option<PlannedSeams> {
        let joint = |node: &Node| node.picked(|own| own?.joint());
        let even = |span| {
            Some(PlannedSeams::Even {
                pieces: self.arg(0)?.arg(3)?.scalar()?,
                seam: Box::new(PlannedSeam {
                    plane: self.arg(1)?.plane()?,
                    joint: joint(self.arg(2)?)?,
                }),
                span: Box::new(span),
            })
        };
        match self.call() {
            "seams_turned" => {
                let PlannedDirection::Cardinal(axis) = self.arg(5)?.direction()? else {
                    return None;
                };
                even(SeamSpan::Turned {
                    axis,
                    angles: [self.arg(3)?.scalar()?, self.arg(4)?.scalar()?],
                })
            }
            "seams_shifted" => even(SeamSpan::Shifted([
                self.arg(3)?.coords()?,
                self.arg(4)?.coords()?,
            ])),
            _ => {
                let all = self.items()?.iter();
                let all = all.map(|seam| {
                    if seam.call() != "seam" {
                        return None;
                    }
                    Some(PlannedSeam {
                        plane: seam.arg(0)?.plane()?,
                        joint: joint(seam.arg(1)?)?,
                    })
                });
                Some(PlannedSeams::Listed(all.collect::<Option<_>>()?))
            }
        }
    }

    /// A part that seams cut into pieces
    pub(super) fn split_part(&self, name: &Key) -> Option<PlannedPart> {
        let whole = self.arg(1)?;
        let mut split = PlannedSplit::new(self.arg(2)?.planned_seams()?).ok()?;
        if let Some(reach) = self.chosen_reach() {
            split.most_reach = Some(reach.picked(|own| match own {
                Some(reach) => Some(Some(reach.length()?)),
                None => Some(None),
            })?);
        }
        let mut names = FeatureNames::new(whole)?;
        let (label, solid) = names.identify(whole, key("base"))?;
        let whole = solid.surface_expr(MAX_SURFACE_DEPTH - 1, &mut names)?;
        let body = Wave2EBody {
            name: label,
            first: PlannedPart::surface_solid(Box::new(SurfaceSolid::Curved(Box::new(
                CurvedSolid::Split {
                    whole: Box::new(whole),
                    split: Box::new(split),
                },
            )))),
            then: vec![],
        };
        PlannedPart::from_recipes(name.clone(), vec![(name.clone(), body)]).ok()
    }

    fn chosen_reach(&self) -> Option<&Node> {
        self.arg(MOST_REACH + SPLIT_SHIFT)
            .filter(|reach| reach.call() == "chosen")
    }

    pub(super) fn has_split_filament(&self) -> bool {
        const FILAMENT: usize = 17;
        self.call() == "split_part" && self.arg(FILAMENT + SPLIT_SHIFT).is_some()
    }

    /// The call of an ordinary part with the same settings, except those that the split has
    pub(super) fn split_settings(&self) -> Option<Node> {
        let Kind::Call("split_part", args) = &self.kind else {
            return None;
        };
        let mut plain = args[..SPLIT_SHIFT].to_vec();
        plain.extend(args[2 * SPLIT_SHIFT..].iter().cloned());
        if self.chosen_reach().is_some() {
            plain[MOST_REACH] = None;
        }
        // turns for single pieces have no field, and this slot makes the settings report them
        const BED: usize = 3;
        if let Some(prints) = &args[BED] {
            plain[BED] = Some(prints.clone());
        }
        Some(self.with_kind(Kind::Call("part", plain)))
    }

    fn mentions(&self, own: &[Key; 2]) -> bool {
        let has = |f: &Formula| own.iter().any(|key| f.parameters().contains(key));
        match &self.kind {
            Kind::Scalar(f) | Kind::Integer(f, _) => has(f),
            Kind::Direction(PlannedDirection::Vector(v)) => v.iter().any(has),
            Kind::Items(items) => items.iter().any(|item| item.mentions(own)),
            Kind::Call(_, args) => args.iter().flatten().any(|arg| arg.value.mentions(own)),
            _ => false,
        }
    }
}

fn formula(expr: &FormulaExpr) -> Formula {
    match expr {
        FormulaExpr::Value(q) => Formula::value(*q),
        FormulaExpr::Parameter(k) => Formula::of(k),
        FormulaExpr::Both(a, op, b) => {
            let (a, b) = (formula(a), formula(b));
            match op {
                FormulaOp::Plus => a + b,
                FormulaOp::Minus => a - b,
                FormulaOp::Times => a * b,
                FormulaOp::Over => a / b,
                FormulaOp::Minimum => a.min(b),
                FormulaOp::Maximum => a.max(b),
            }
        }
        FormulaExpr::Negative(x) => -formula(x),
        FormulaExpr::Squared(x) => formula(x).squared(),
        FormulaExpr::Absolute(x) => formula(x).abs(),
        FormulaExpr::Sin(x) => formula(x).sin(),
        FormulaExpr::Cos(x) => formula(x).cos(),
        FormulaExpr::Tan(x) => formula(x).tan(),
        FormulaExpr::PositiveLength(x) => formula(x).positive_length(),
        FormulaExpr::Sqrt(x) => formula(x).sqrt(),
        FormulaExpr::Floor(x) => formula(x).floor(),
    }
}

/// A round number and the number of rounds, as parameters that never leave this module
struct Rounds([Key; 2]);

impl Rounds {
    fn is_free(&self, expr: &FormulaExpr) -> bool {
        let used = formula(expr).parameters();
        !self.0.iter().any(|key| used.contains(key))
    }

    /// The factor of an expression that is a multiple of the round number
    fn multiple(&self, expr: &FormulaExpr) -> Option<Formula> {
        match expr {
            FormulaExpr::Parameter(k) if *k == self.0[0] => Some(Formula::number(1.)),
            FormulaExpr::Negative(x) => Some(-self.multiple(x)?),
            FormulaExpr::Both(a, FormulaOp::Times, b) if self.is_free(a) => {
                Some(formula(a) * self.multiple(b)?)
            }
            FormulaExpr::Both(a, FormulaOp::Times, b) if self.is_free(b) => {
                Some(self.multiple(a)? * formula(b))
            }
            _ => None,
        }
    }

    /// The start and the slope over the share of the rounds, if it is a straight line
    fn line(&self, expr: &FormulaExpr) -> Option<[Option<Formula>; 2]> {
        use FormulaOp::{Minus, Over, Plus, Times};
        if self.is_free(expr) {
            return Some([Some(formula(expr)), None]);
        }
        let join = |a: Option<Formula>, b: Option<Formula>| match (a, b) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        Some(match expr {
            FormulaExpr::Both(a, Over, b) if matches!(b.as_ref(), FormulaExpr::Parameter(k) if *k == self.0[1]) => {
                [None, Some(self.multiple(a)?)]
            }
            FormulaExpr::Both(a, Over, b) if self.is_free(b) => {
                self.line(a)?.map(|part| Some(part? / formula(b)))
            }
            FormulaExpr::Both(a, Times, b) if self.is_free(b) => {
                self.line(a)?.map(|part| Some(part? * formula(b)))
            }
            FormulaExpr::Both(a, Times, b) if self.is_free(a) => {
                self.line(b)?.map(|part| Some(formula(a) * part?))
            }
            FormulaExpr::Both(a, Plus, b) => {
                let ([a0, a1], [b0, b1]) = (self.line(a)?, self.line(b)?);
                [join(a0, b0), join(a1, b1)]
            }
            FormulaExpr::Both(a, Minus, b) => {
                let ([a0, a1], b) = (self.line(a)?, self.line(b)?);
                let [b0, b1] = b.map(|part| Some(-part?));
                [join(a0, b0), join(a1, b1)]
            }
            FormulaExpr::Negative(x) => self.line(x)?.map(|part| Some(-part?)),
            _ => return None,
        })
    }

    fn ends(&self, own: &Formula) -> Option<[Formula; 2]> {
        Some(match self.line(own.view())? {
            [Some(start), None] => [start.clone(), start],
            [Some(start), Some(slope)] => [start.clone(), start + slope],
            [None, Some(slope)] => [slope.clone() * 0., slope],
            [None, None] => return None,
        })
    }
}

impl Lower<'_> {
    /// The value of a `match` that only hands errors on
    pub(super) fn fallible(&mut self, value: &Expr, arms: &[Arm]) -> Option<Value> {
        let (name, then) = success(arms)?;
        let value = self.expr(value);
        if matches!(value.kind, Kind::Unknown) {
            self.omitted(self.active.clone(), IntentKind::Features, value.span);
            return Some(value);
        }
        value.calls(&mut self.calls, &self.active);
        self.with_local(name.span, value, |s| Some(s.expr(then)))
    }

    /// A place along a wire from numbers and lengths over the length of that wire
    pub(super) fn along(&mut self, span: Span, [a, b]: [&Value; 2], op: Binary) -> Option<Kind> {
        let zero = || Formula::mm(0.);
        let made = match (op, along(a), along(b)) {
            (Binary::Divide, None, None) if b.is_along_wire() => Along {
                share: Formula::number(0.),
                run: a.length()?,
                wire: b.argument(0)?.clone(),
            },
            (Binary::Add, Some(own), None) => Along {
                share: own.share + b.scalar()?,
                ..own
            },
            (Binary::Subtract, Some(own), None) => Along {
                share: own.share - b.scalar()?,
                ..own
            },
            (Binary::Add, None, Some(own)) => Along {
                share: a.scalar()? + own.share,
                ..own
            },
            (Binary::Subtract, None, Some(own)) => Along {
                share: a.scalar()? - own.share,
                run: zero() - own.run,
                wire: own.wire,
            },
            (Binary::Multiply, Some(own), None) | (Binary::Multiply, None, Some(own)) => {
                let by = if a.call() == "along" { b } else { a }.scalar()?;
                Along {
                    share: own.share * by.clone(),
                    run: own.run * by,
                    wire: own.wire,
                }
            }
            _ => return None,
        };
        let share = self.node(span, Kind::Scalar(made.share));
        let run = self.node(span, Kind::Scalar(made.run));
        Some(Kind::Call(
            "along",
            vec![arg(share), arg(run), Some(made.wire)],
        ))
    }

    /// Joints that a selection chooses between, which columns of numbers cannot hold
    pub(super) fn alternatives(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        values: &[Value],
    ) -> Option<Value> {
        if !values.iter().all(|value| value.joint().is_some()) {
            return None;
        }
        let options = values.iter().cloned().map(arg).collect();
        let made = self.chosen(span, choice, labels, options);
        let mut switches: Switches = values
            .iter()
            .flat_map(|value| value.chosen_by.iter().cloned())
            .collect();
        switches.remove(choice);
        Some(made.with_switches(&switches))
    }

    fn chosen(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        options: Vec<Option<Resolved>>,
    ) -> Value {
        let arms = labels.iter().enumerate();
        let arms = arms
            .map(|(i, label)| (label.clone(), Formula::number(i as f64)))
            .collect();
        let index = self.derived(span, "option", Rule::Lookup(choice.clone(), arms));
        let index = self.node(span, Kind::Scalar(Formula::of(&index)));
        let mut args = vec![arg(index)];
        args.extend(options);
        self.node(span, Kind::Call("chosen", args))
    }

    /// `if switch { None } else { Some(value) }`, where both sides stay in the model
    pub(super) fn optional_arms(
        &mut self,
        choice: &Key,
        on: bool,
        [then, otherwise]: [Option<&Block>; 2],
        span: Span,
    ) -> Option<Value> {
        let content = |block: &Block| -> Option<Option<Expr>> {
            if !block.statements.is_empty() {
                return None;
            }
            match &bare(block.result.as_deref()?).kind {
                ExprKind::Name(name)
                    if name.text.as_ref() == "None"
                        && self.syntax.declaration(name.span).is_none() =>
                {
                    Some(None)
                }
                ExprKind::Call { name, arguments }
                    if name.text.as_ref() == "Some" && arguments.len() == 1 =>
                {
                    Some(Some(arguments[0].value.clone()))
                }
                _ => None,
            }
        };
        let sides = [content(then?)?, content(otherwise?)?];
        let labels = [on, !on].map(|label| label.to_string());
        let mut options = vec![];
        for (label, side) in labels.iter().zip(sides) {
            let Some(side) = side else {
                options.push(None);
                continue;
            };
            let value = self.in_arm(choice, vec![label.clone()], |s| s.expr(&side));
            value.scalar()?;
            options.push(arg(value));
        }
        Some(self.chosen(span, choice, &labels, options))
    }

    /// How many pieces fit on the bed, as a formula over the bed and the joint
    pub(super) fn pieces_for(&mut self, node: &Node) -> Option<Value> {
        let length = node.arg(1)?.length()?;
        let joint = node.arg(2)?;
        let zero = || Formula::mm(0.);
        let reach = |own: &Node| Some(own.joint()?.reach().cloned().unwrap_or_else(zero));
        let reach = if let Kind::Call("chosen", options) = &joint.kind {
            let index = joint.arg(0)?.scalar()?;
            let FormulaExpr::Parameter(index) = index.view() else {
                return None;
            };
            let Some(Rule::Lookup(choice, arms)) = self.rules.get(index).cloned() else {
                return None;
            };
            let options = options[1..].iter().zip(arms);
            let arms = options
                .map(|(option, (label, _))| Some((label, reach(&option.as_ref()?.value)?)))
                .collect::<Option<_>>()?;
            Formula::of(&self.derived(node.span, "reach", Rule::Lookup(choice, arms)))
        } else {
            reach(joint)?
        };
        let room = Formula::of(&self.derived(node.span, "bed_room", Rule::BedRoom));
        let count = self.node(
            node.span,
            Kind::Scalar(Parameters::pieces(length, room, reach)),
        );
        let args = [node.argument(0), node.argument(1), node.argument(2)];
        let mut args: Vec<_> = args.into_iter().map(Option::<&Resolved>::cloned).collect();
        args.push(arg(count));
        Some(self.node(node.span, Kind::Call("pieces_for", args)))
    }

    /// Seams that a loop spreads evenly over a number of pieces that is only known on a rebuild
    pub(super) fn even_seams(
        &mut self,
        step: &For,
        span: Span,
        [from, pieces]: [&Value; 2],
        to: &Expr,
    ) -> Option<Value> {
        let (Target::Name(index), ExprKind::Name(count)) = (&step.target, &bare(to).kind) else {
            return None;
        };
        if from.integer() != Some(1) || step.guard.is_some() || step.state.is_some() {
            return None;
        }
        let count = self.syntax.declaration(count.span)?;
        let rounds = Rounds(["seam_round", "seam_rounds"].map(|name| {
            let mut own = key(name);
            while self.parameter_names.contains(&own) {
                own = key(&format!("{own}_"));
            }
            own
        }));
        let [at, all] = [(index.span, 0), (count, 1)]
            .map(|(span, i)| self.node(span, Kind::Scalar(Formula::of(&rounds.0[i]))));
        // the steps of the pattern round leave no trace in the model
        let before = self.checkpoint();
        let calls = self.calls.clone();
        let seam = self.with_local(count, all, |s| {
            s.with_local(index.span, at, |s| s.scoped(&step.body))
        });
        let mut own = self.formulas[before.formulas()..].iter();
        let is_left_over = own.any(|(_, _, f)| !rounds.is_free(f.view()));
        let Some(seam) = seam.filter(|seam| seam.call() == "seam" && !is_left_over) else {
            self.roll_back(before);
            return None;
        };
        self.calls = calls;
        let (plane, joint) = (seam.argument(0)?, seam.argument(1)?);
        let pieces = arg(pieces.clone());
        let by = plane.value.arg(1);
        let turn = by.filter(|by| plane.value.call() == "moved" && by.call() == "turn");
        let args = if let Some(turn) = turn {
            let base = plane.value.argument(0)?;
            let around = turn.argument(1)?;
            around.value.direction()?;
            let ends = rounds.ends(&turn.arg(0)?.scalar()?)?;
            let [low, high] = ends.map(|end| arg(self.node(span, Kind::Scalar(end))));
            vec![
                pieces,
                Some(base.clone()),
                Some(joint.clone()),
                low,
                high,
                Some(around.clone()),
            ]
        } else {
            let (origin, normal, x) = super::sketch::plane_parts(plane.value.plane()?);
            let ends: Vec<_> = origin
                .iter()
                .map(|f| rounds.ends(f))
                .collect::<Option<_>>()?;
            let mut point = |of: &dyn Fn(&[Formula; 2]) -> Formula| {
                let items = ends
                    .iter()
                    .map(|end| self.node(span, Kind::Scalar(of(end))))
                    .collect();
                self.node(span, Kind::Items(items))
            };
            let still = point(&|_| Formula::mm(0.));
            let (low, high) = (point(&|end| end[0].clone()), point(&|end| end[1].clone()));
            let normal = self.node(span, Kind::Direction(normal));
            let mut base = self.node(span, Kind::Call("plane", vec![arg(still), arg(normal)]));
            if let Some(x) = x {
                let x = self.node(span, Kind::Direction(x));
                base = self.node(span, Kind::Call("with_x", vec![arg(base), arg(x)]));
            }
            vec![pieces, arg(base), Some(joint.clone()), arg(low), arg(high)]
        };
        let name = if turn.is_some() {
            "seams_turned"
        } else {
            "seams_shifted"
        };
        let made = self.node(span, Kind::Call(name, args));
        (!made.mentions(&rounds.0)).then_some(made)
    }

    /// The longest piece for the bed of the current printer, in mm
    pub(super) fn bed_room(&self) -> f64 {
        // half a gap to the next part on each side, as `Printer::pieces_for` keeps
        const SPACING: f64 = 5.;
        let (bed, margin) = (self.printer.bed(), self.printer.bed_margin());
        let across = |size: Length, low: Length, high: Length| {
            (size.in_mm() / 2. - high.in_mm()) - (size.in_mm() / -2. + low.in_mm())
        };
        let width = across(bed.width, margin.left(), margin.right());
        let depth = across(bed.depth, margin.front(), margin.back());
        width.min(depth) - 2. * SPACING
    }

    /// Whether no edit can stop this solid, so that a model may leave it unused
    pub(super) fn always_builds(&self, own: &Node) -> bool {
        let sizes = match own.call() {
            "box" => 3,
            "cylinder" => 2,
            _ => return false,
        };
        let fixed = self.constants();
        let value = |f: &Formula| fixed.value_of(f).ok().map(|q| q.value);
        let is_size = |i| {
            let size = own.arg(i).and_then(Node::length);
            size.and_then(|f| value(&f))
                .is_some_and(|v| (1e-3..1e4).contains(&v))
        };
        let is_place = own.arg(sizes).is_none_or(|at| {
            let at = at.coords::<3>();
            at.is_some_and(|at| at.iter().all(|f| value(f).is_some()))
        });
        !own.extra(sizes + 1) && is_place && (0..sizes).all(is_size)
    }

    /// Whether no error on the way to this number can change what `floor`, `ceil` or `round` gives
    pub(super) fn rounds_safely(&self, name: &str, own: &Formula) -> bool {
        self.constant(own).is_some_and(|value| {
            let step = if name == "round" { value + 0.5 } else { value };
            (step - step.round()).abs() > 1e-6 * value.abs().max(1.)
        })
    }

    /// Whether the parameters of a formula only cancel, which leaves a rounding error that changes
    /// with them
    pub(super) fn only_cancels(&self, own: &Formula) -> bool {
        self.constants().value_of(own).is_err() && self.constant(own).is_some()
    }

    /// The value of a formula whose parameters are fixed or cancel, as in `(a + 1mm - a) / 2mm`
    pub(super) fn constant(&self, own: &Formula) -> Option<f64> {
        let fixed = self.constants();
        if let Ok(q) = fixed.value_of(own) {
            return Some(q.value);
        }
        let (value, slopes) = straight(own.view(), &fixed)?;
        (value.is_finite() && slopes.values().all(|slope| *slope == 0.)).then_some(value)
    }
}

/// A sum of multiples of parameters, and the rest
fn straight(expr: &FormulaExpr, fixed: &Parameters) -> Option<(f64, BTreeMap<Key, f64>)> {
    if let Ok(q) = fixed.value_of(&formula(expr)) {
        return Some((q.value, BTreeMap::new()));
    }
    let scaled = |(value, slopes): (f64, BTreeMap<Key, f64>), by: &dyn Fn(f64) -> f64| {
        let slopes = slopes.into_iter().map(|(k, slope)| (k, by(slope)));
        (by(value), slopes.collect::<BTreeMap<_, _>>())
    };
    Some(match expr {
        FormulaExpr::Parameter(k) => (0., BTreeMap::from([(k.clone(), 1.)])),
        FormulaExpr::Negative(x) => scaled(straight(x, fixed)?, &|v| -v),
        FormulaExpr::Both(a, op @ (FormulaOp::Plus | FormulaOp::Minus), b) => {
            let sign = if *op == FormulaOp::Plus { 1. } else { -1. };
            let (mut value, mut slopes) = straight(a, fixed)?;
            let (other, more) = straight(b, fixed)?;
            value += sign * other;
            for (k, slope) in more {
                *slopes.entry(k).or_default() += sign * slope;
            }
            (value, slopes)
        }
        FormulaExpr::Both(a, FormulaOp::Over, b) => {
            let by = fixed.value_of(&formula(b)).ok()?.value;
            scaled(straight(a, fixed)?, &|v| v / by)
        }
        FormulaExpr::Both(a, FormulaOp::Times, b) => {
            let (own, by) = match (straight(a, fixed)?, straight(b, fixed)?) {
                (own, (by, none)) if none.is_empty() => (own, by),
                ((by, none), own) if none.is_empty() => (own, by),
                _ => return None,
            };
            scaled(own, &|v| v * by)
        }
        _ => return None,
    })
}

impl Lower<'_> {
    /// A case of an enum of the model itself, which has no call
    pub(super) fn own_case(&self, e: &Expr) -> Option<Kind> {
        let ExprKind::Case {
            case, arguments, ..
        } = &e.kind
        else {
            return None;
        };
        let is_own = arguments.is_empty() && self.syntax.call(e).is_none();
        is_own.then(|| Kind::Text(case.text.to_string()))
    }
}
