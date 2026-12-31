//! Work on a finished solid: holes, pockets and bosses, and edits of the features that it has

use std::collections::HashSet;
use std::sync::Arc;

use feruscad_files::{History, Primitive, Prism};
use feruscad_kernel::{
    self as kernel, EditError, FeatureError, FeatureErrorKind, InspectErrorKind, Limit, Placement,
    ShapeError, ShapeErrorKind, Tolerance,
};
use feruscad_units::{Angle, Length};

use crate::construction::{DepthPolicy, DirectEdit, DrillHead, DrillRecord, FeatureId, OpaqueEdit};
use crate::drawing::Drawing;
use crate::face::Faces;
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result, coded};
use crate::feature::Feature;
use crate::operation::{Source, Transform};
use crate::parametric::{
    AdvancedOp, Dim, DimPoint3, FaceWork, RecordedSolid, ScopeTag, ShapeOpRecipe, solid_recipe,
};
use crate::place::{Axis, Direction, Plane};
use crate::point::Point3;
use crate::solid::{Solid, cone};

/// Where a drill goes, how wide and how deep
///
/// ```
/// use feruscad::{Direction, Drill, Point3, Solid, degrees, mm};
///
/// # fn main() -> feruscad::Result<()> {
/// let plate = Solid::block(mm(20.0), mm(20.0), mm(5.0), Point3::ORIGIN)?;
/// let top = Point3::new(mm(0.0), mm(0.0), mm(2.5));
/// let screw = Drill::through(top, -Direction::Z, mm(2.1));
/// let part = plate.drill(screw.countersunk(mm(4.2), degrees(90.0)))?;
/// assert_eq!(part.features()?.len(), 1);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drill {
    pub(crate) axis: Axis,
    pub(crate) radius: Length,
    pub(crate) depth: DepthPolicy,
    pub(crate) head: DrillHead,
}

impl Drill {
    /// A hole of this radius through the whole solid
    ///
    /// `at` is any point on its axis, and `way` the way that the drill moves, so down for a hole
    /// from the top. With a head, `at` is the place where the drill enters
    pub fn through(at: impl Into<Point3>, way: Direction, radius: Length) -> Self {
        Self {
            axis: Axis {
                through: at.into(),
                direction: way,
            },
            radius,
            depth: DepthPolicy::Through,
            head: DrillHead::Plain,
        }
    }

    /// A hole of this radius with a flat floor, so far below the place where the drill enters
    ///
    /// A head has to end above that floor or on it
    pub fn blind(at: impl Into<Point3>, way: Direction, radius: Length, depth: Length) -> Self {
        Self {
            depth: DepthPolicy::Blind(depth),
            ..Self::through(at, way, radius)
        }
    }

    /// The same as [`through`](Self::through) with a place and a radius that can be formulas of a
    /// [`ParamScope`](crate::ParamScope)
    pub fn through_dim(
        at: impl Into<DimPoint3>,
        way: Direction,
        radius: impl Into<Dim<Length>>,
    ) -> DimDrill {
        DimDrill {
            at: at.into(),
            axis: way,
            radius: radius.into(),
            depth: None,
            head: DimDrillHead::Plain,
        }
    }

    /// The same as [`blind`](Self::blind) with a place and sizes that can be formulas
    ///
    /// The place has to stay on the surface for every edit, so its height is the same formula as
    /// that of the stock
    pub fn blind_dim(
        at: impl Into<DimPoint3>,
        way: Direction,
        radius: impl Into<Dim<Length>>,
        depth: impl Into<Dim<Length>>,
    ) -> DimDrill {
        DimDrill {
            depth: Some(depth.into()),
            ..Self::through_dim(at, way, radius)
        }
    }

    /// The same with a flat step for the head of a cap screw where the drill enters
    #[must_use]
    pub fn counterbored(self, radius: Length, depth: Length) -> Self {
        Self {
            head: DrillHead::Counterbore { radius, depth },
            ..self
        }
    }

    /// The same with a cone for a flat head screw where the drill enters: its radius at the surface
    /// and its full angle, usually 90 degrees
    #[must_use]
    pub fn countersunk(self, radius: Length, angle: Angle) -> Self {
        Self {
            head: DrillHead::Countersink { radius, angle },
            ..self
        }
    }

    fn options(self) -> kernel::DrillOptions {
        kernel::DrillOptions {
            depth: match self.depth {
                DepthPolicy::Through => None,
                DepthPolicy::Blind(depth) => Some(depth.in_mm()),
            },
            head: match self.head {
                DrillHead::Plain => kernel::DrillHead::Plain,
                DrillHead::Counterbore { radius, depth } => kernel::DrillHead::Counterbore {
                    radius: radius.in_mm(),
                    depth: depth.in_mm(),
                },
                DrillHead::Countersink { radius, angle } => kernel::DrillHead::Countersink {
                    radius: radius.in_mm(),
                    degrees: angle.in_degrees(),
                },
            },
            ..kernel::DrillOptions::through(
                self.axis.through.into(),
                self.axis.direction.0,
                self.radius.in_mm(),
            )
        }
    }
}

/// A [`Drill`] whose place and sizes can be formulas, for [`Solid::drill_dim`]
///
/// [`Drill::through_dim`] and [`Drill::blind_dim`] make one
#[derive(Clone, Debug, PartialEq)]
pub struct DimDrill {
    pub(crate) at: DimPoint3,
    pub(crate) axis: Direction,
    pub(crate) radius: Dim<Length>,
    /// None for a hole through everything
    pub(crate) depth: Option<Dim<Length>>,
    pub(crate) head: DimDrillHead,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DimDrillHead {
    Plain,
    Counterbore {
        radius: Dim<Length>,
        depth: Dim<Length>,
    },
    Countersink {
        radius: Dim<Length>,
        angle: Dim<Angle>,
    },
}

impl DimDrill {
    /// A flat step at the mouth with a radius and depth that can be formulas.
    #[must_use]
    pub fn counterbored(
        mut self,
        radius: impl Into<Dim<Length>>,
        depth: impl Into<Dim<Length>>,
    ) -> Self {
        self.head = DimDrillHead::Counterbore {
            radius: radius.into(),
            depth: depth.into(),
        };
        self
    }

    /// A cone at the mouth with a radius and full angle that can be formulas.
    #[must_use]
    pub fn countersunk(
        mut self,
        radius: impl Into<Dim<Length>>,
        angle: impl Into<Dim<Angle>>,
    ) -> Self {
        self.head = DimDrillHead::Countersink {
            radius: radius.into(),
            angle: angle.into(),
        };
        self
    }

    /// The drill with the parameters as they were declared
    pub fn value(&self) -> Drill {
        Drill {
            axis: Axis {
                through: self.at.value(),
                direction: self.axis,
            },
            radius: self.radius.value(),
            depth: match &self.depth {
                None => DepthPolicy::Through,
                Some(depth) => DepthPolicy::Blind(depth.value()),
            },
            head: match &self.head {
                DimDrillHead::Plain => DrillHead::Plain,
                DimDrillHead::Counterbore { radius, depth } => DrillHead::Counterbore {
                    radius: radius.value(),
                    depth: depth.value(),
                },
                DimDrillHead::Countersink { radius, angle } => DrillHead::Countersink {
                    radius: radius.value(),
                    angle: angle.value(),
                },
            },
        }
    }

    pub(crate) fn tag(&self) -> ScopeTag {
        let depth = self.depth.as_ref().map_or(ScopeTag::Literal, Dim::tag);
        let head = match &self.head {
            DimDrillHead::Plain => ScopeTag::Literal,
            DimDrillHead::Counterbore { radius, depth } => radius.tag().with(depth.tag()),
            DimDrillHead::Countersink { radius, angle } => radius.tag().with(angle.tag()),
        };
        ScopeTag::all([self.at.tag(), self.radius.tag(), depth, head])
    }
}

impl From<Drill> for DimDrill {
    fn from(drill: Drill) -> Self {
        let mut hole = Drill::through_dim(drill.axis.through, drill.axis.direction, drill.radius);
        if let DepthPolicy::Blind(depth) = drill.depth {
            hole.depth = Some(depth.into());
        }
        match drill.head {
            DrillHead::Plain => hole,
            DrillHead::Counterbore { radius, depth } => hole.counterbored(radius, depth),
            DrillHead::Countersink { radius, angle } => hole.countersunk(radius, angle),
        }
    }
}

/// Match the shared IR's mouth check. The shaft alone can reach stock even when
/// a head cuts nothing, or only the last fraction of its intended depth.
fn check_head(
    before: &kernel::Solid,
    made: &kernel::Solid,
    drill: &kernel::DrillOptions,
) -> Result<()> {
    if drill.head == kernel::DrillHead::Plain {
        return Ok(());
    }
    let names = made.face_names();
    let name = (1..)
        .map(|n| format!("drill{n}"))
        .find(|name| names.iter().all(|own| own.as_ref() != name))
        .expect("a free name");
    let named = made
        .with_new_faces_named(&name, before)
        .map_err(|e| Fault::new(FaultCode::Missed, "drill", e.to_string()))?;
    let own: HashSet<_> = named
        .named_triangles()
        .into_iter()
        .filter(|(feature, _)| feature.feature_name() == name)
        .flat_map(|(_, triangles)| triangles)
        .collect();
    let along = drill.axis.vector();
    let corners = made.corners();
    let mut near = HashSet::new();
    let chord = 0.01; // Standard chord tolerance, as in the shared IR.
    for side in own.iter().flat_map(|t| t.sides()) {
        let point = corners[side];
        let from = made.points()[point] - drill.at;
        if from.cross(along).len() > drill.radius + chord {
            let below = from.dot(along);
            if below <= kernel::SPECK {
                return Ok(());
            }
            if below <= chord + kernel::SPECK {
                near.insert(point);
            }
        }
    }
    // Allow a chord of error only where an adjacent curved surface faces the mouth.
    if !near.is_empty()
        && made.topology().is_ok_and(|topology| {
            topology.faces().iter().any(|face| {
                !matches!(
                    face.surface(),
                    kernel::Surface::Flat { .. } | kernel::Surface::Unknown { flat: true, .. }
                ) && face.triangles().iter().any(|t| {
                    let normal = made.normal(*t);
                    !own.contains(t)
                        && normal.dot(along) < -1e-6 * normal.len()
                        && t.sides().iter().any(|&h| near.contains(&corners[h]))
                })
            })
        })
    {
        return Ok(());
    }
    Err(Fault::new(
        FaultCode::Missed,
        "drill",
        "the head is cut short or lost at the mouth",
    ))
}

/// What the edge between two faces looks like
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeFinish {
    /// The faces meet in a line
    Sharp,
    /// A round of this radius
    Round(Length),
    /// A chamfer that takes this much off both faces
    Chamfer(Length),
}

/// Holes, pockets and bosses on a finished solid
impl Solid {
    /// Drills a round hole
    ///
    /// On a slope or beside a wall, the drill also takes away what stands over the mouth. A drill
    /// that misses the solid, comes out of it at the mouth or starts inside of it is refused
    pub fn drill(&self, hole: Drill) -> Result<Self> {
        self.drill_with_id(hole, None)
    }

    /// Drills a round hole whose place and sizes can be formulas
    pub fn drill_dim(&self, hole: impl Into<DimDrill>) -> Result<Self> {
        self.drill_with_id(hole, None)
    }

    pub(crate) fn drill_with_id(
        &self,
        hole: impl Into<DimDrill>,
        id: Option<FeatureId>,
    ) -> Result<Self> {
        let drill = hole.into();
        drill.tag().unmixed().step("drill")?;
        let hole = drill.value();
        let options = hole.options();
        let drilled = self.0.drill_traced(&options);
        let (made, tool) = drilled.map_err(|e| Fault::of_machining("drill", e))?;
        check_head(&self.0, &made, &options)?;
        let record = DrillRecord::new(self, hole, tool, &made, id);
        Ok(self
            .drilled(Arc::new(made), Arc::new(record))
            .with_recipe(RecordedSolid::Drill {
                base: self.recipe().clone(),
                drill,
            }))
    }

    /// The plane of a drawing on a flat face, with its origin in the middle of the face
    ///
    /// On a level top, x and y of the drawing run like those of the part. On a wall, y points up
    /// and x to the right, seen from outside
    pub fn sketch_plane(&self, face: impl Into<Faces>) -> Result<Plane> {
        let plane = self.0.sketch_plane(Some(&face.into().0));
        plane
            .map(Plane)
            .map_err(|e| Fault::of_machining("sketch plane", e))
    }

    /// Cuts a drawing into a flat face, so deep. [`sketch_plane`](Self::sketch_plane) tells where
    /// the drawing lies
    pub fn pocket(&self, face: impl Into<Faces>, drawing: &Drawing, depth: Length) -> Result<Self> {
        self.pocket_dim(face, drawing, depth)
    }

    /// The same with a depth that can be a formula
    pub fn pocket_dim(
        &self,
        face: impl Into<Faces>,
        drawing: &Drawing,
        depth: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let face = face.into();
        let deep = depth.into();
        drawing.1.tag().with(deep.tag()).unmixed().step("pocket")?;
        let depth = deep.value();
        let cut = self.0.pocket(
            &drawing.0,
            depth.in_mm(),
            Some(&face.0),
            Tolerance::STANDARD,
        );
        let made = cut.map_err(|e| Fault::of_machining("pocket", e))?;
        let (prism, plane) = self.on_face(&face.0, drawing, -depth)?;
        Ok(self
            .less(
                made,
                vec![prism],
                Transform::Pocket
                    .on(self, [])
                    .with(drawing)
                    .faces(self, &face)
                    .with(&depth),
            )
            .with_recipe(RecordedSolid::OnFace {
                base: self.recipe().clone(),
                face: face.1,
                plane,
                drawing: drawing.1.clone(),
                work: FaceWork::Pocket(deep),
            }))
    }

    /// Raises a drawing from a flat face, so high. [`sketch_plane`](Self::sketch_plane) tells where
    /// the drawing lies
    pub fn boss(&self, face: impl Into<Faces>, drawing: &Drawing, height: Length) -> Result<Self> {
        self.boss_dim(face, drawing, height)
    }

    /// The same with a height that can be a formula
    pub fn boss_dim(
        &self,
        face: impl Into<Faces>,
        drawing: &Drawing,
        height: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let face = face.into();
        let high = height.into();
        drawing.1.tag().with(high.tag()).unmixed().step("boss")?;
        let height = high.value();
        let raised = self.0.boss(
            &drawing.0,
            height.in_mm(),
            Some(&face.0),
            Tolerance::STANDARD,
        );
        let made = raised.map_err(|e| Fault::of_machining("boss", e))?;
        let (prism, plane) = self.on_face(&face.0, drawing, height)?;
        Ok(self
            .plus(
                made,
                prism,
                Transform::Boss
                    .on(self, [])
                    .with(drawing)
                    .faces(self, &face)
                    .with(&height),
            )
            .with_recipe(RecordedSolid::OnFace {
                base: self.recipe().clone(),
                face: face.1,
                plane,
                drawing: drawing.1.clone(),
                work: FaceWork::Boss(high),
            }))
    }

    /// A drawing on a flat face as the start of a prism
    fn on_face(
        &self,
        face: &kernel::ChosenFaces,
        drawing: &Drawing,
        height: Length,
    ) -> Result<(History, kernel::Plane)> {
        let plane = self
            .0
            .sketch_plane(Some(face))
            .map_err(|e| Fault::of_machining("sketch plane", e))?;
        Ok((
            History::prism(Prism {
                drawing: Arc::clone(&drawing.0),
                plane,
                height: height.in_mm(),
            }),
            plane,
        ))
    }

    /// A block whose top runs through heights on a grid, such as a landscape
    ///
    /// The rows go along y and the columns along x, spread over `width` and `depth`. The bottom
    /// lies `base` below the lowest point
    pub fn relief(
        heights: &[Vec<Length>],
        width: Length,
        depth: Length,
        base: Length,
    ) -> Result<Self> {
        let grid = ReliefGrid::new(heights, width, depth, base);
        Ok(Source::Relief
            .make(grid.build()?)
            .of_op(solid_recipe::relief(&grid), &[]))
    }

    /// Cut a [relief](Self::relief) positioned on a datum plane.
    pub fn relief_cut(
        &self,
        on: impl Into<crate::DimPlane>,
        heights: &[Vec<Length>],
        width: Length,
        depth: Length,
        base: Length,
    ) -> Result<Self> {
        let on = on.into();
        let grid = ReliefGrid::new(heights, width, depth, base);
        let tool = grid
            .build()?
            .moved(kernel::Affine::onto(on.plane.0))
            .step("relief cut")?;
        let made = self.0.cut(&tool).step("relief cut")?;
        let taken = Source::Relief.make(tool);
        Ok(self
            .less(
                made,
                vec![taken.history().clone()],
                Transform::ReliefCut.on(self, [&taken]),
            )
            .of_edit(self, solid_recipe::relief_cut(on, &grid)))
    }
}

#[derive(Debug)]
pub(crate) struct ReliefGrid {
    pub rows: Vec<Vec<f64>>,
    pub options: kernel::ReliefOptions,
}

impl ReliefGrid {
    fn new(heights: &[Vec<Length>], width: Length, depth: Length, base: Length) -> Self {
        let rows: Vec<Vec<f64>> = heights
            .iter()
            .map(|row| row.iter().map(|z| z.in_mm()).collect())
            .collect();
        let options = kernel::ReliefOptions {
            width: Some(width.in_mm()),
            depth: Some(depth.in_mm()),
            scale_z: 1.0,
            base: base.in_mm(),
        };
        Self { rows, options }
    }
    fn build(&self) -> Result<kernel::Solid> {
        kernel::relief(&self.rows, self.options).map_err(|e| Fault::of_machining("relief", e))
    }
}

/// Edits of what is there
impl Solid {
    /// Moves faces outward by a distance, or into the material for one below zero, and keeps the
    /// rest where it is
    ///
    /// A flat face moves the way it looks, and the wall of a hole, a boss or a pin gets another
    /// radius. The faces beside them grow or shrink, and rounds, chamfers and countersinks keep
    /// their size and follow. So a plate gets thicker, a boss longer or a pocket wider, whatever is
    /// in it. [`stretched_at`](Self::stretched_at) also takes along what lies in front
    pub fn push_faces(&self, faces: impl Into<Faces>, distance: Length) -> Result<Self> {
        self.push_faces_dim(faces, distance)
    }

    /// Push a named region by a distance that can be a formula.
    pub fn push_faces_dim(
        &self,
        faces: impl Into<Faces>,
        distance: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let faces = faces.into();
        let distance = distance.into();
        distance.tag().unmixed().step("push faces")?;
        let origin = faces.1.clone();
        let pushed = self.0.push_faces(&faces.0, distance.value().in_mm());
        let solid = self.edited(DirectEdit::Push(faces, distance.value()), pushed)?;
        Ok(solid.with_shape_op(
            self,
            ShapeOpRecipe::advanced(AdvancedOp::PushFaces(origin, distance)),
        ))
    }

    /// Moves a hole, slot, pocket, boss or post, with the rounds and chamfers beside it
    ///
    /// `by` is the way from the old place to the new one. What it leaves closes, and what it meets
    /// opens. Along its own axis a boss gets longer, and a blind hole deeper. Refused where it would
    /// run into something else or over an edge
    pub fn move_feature(&self, feature: &Feature, by: impl Into<Point3>) -> Result<Self> {
        let by = by.into();
        let moved = self.0.move_feature(feature.kernel(), by.into());
        let made = self.edited(DirectEdit::Move(feature.clone(), by), moved)?;
        Ok(made.of_moved_feature(self, feature.found_by(), by))
    }

    /// Gives a round hole or boss another radius. Its place, depth, floor and head stay, and so do
    /// the rounds at its ends
    ///
    /// A hole has to stay narrower than its head
    pub fn resize_feature(&self, feature: &Feature, radius: Length) -> Result<Self> {
        let sized = self
            .0
            .resize_feature(feature.kernel(), 2.0 * radius.in_mm());
        let made = self.edited(DirectEdit::Resize(feature.clone(), radius), sized)?;
        Ok(made.of_resized_feature(self, feature.found_by(), radius))
    }

    /// Gives a rounded or chamfered edge another shape: sharp, a round or a chamfer
    ///
    /// For a hole with a countersink, that is the edge at its mouth
    pub fn change_edge(&self, feature: &Feature, finish: EdgeFinish) -> Result<Self> {
        let requested = match finish {
            EdgeFinish::Sharp => kernel::EdgeFinish::Sharp,
            EdgeFinish::Round(radius) => kernel::EdgeFinish::Round(radius.in_mm()),
            EdgeFinish::Chamfer(size) => kernel::EdgeFinish::Bevel(size.in_mm()),
        };
        let changed = self.0.change_edge(feature.kernel(), requested);
        let made = self.edited(DirectEdit::ChangeEdge(feature.clone(), finish), changed)?;
        Ok(made.of_changed_edge(self, feature.found_by(), finish))
    }

    /// The result of an edit of a feature. One of another solid is told with the one that is most
    /// like it here
    fn edited(
        &self,
        edit: DirectEdit,
        done: std::result::Result<kernel::Solid, EditError>,
    ) -> Result<Self> {
        let step = edit.operation();
        let made = match (done, &edit) {
            (
                Err(EditError::Shape(e)),
                DirectEdit::Move(feature, _)
                | DirectEdit::Resize(feature, _)
                | DirectEdit::ChangeEdge(feature, _),
            ) if e.kind == ShapeErrorKind::WrongSolid => {
                return Err(self.topology()?.foreign_feature(step, feature));
            }
            (done, _) => done.map_err(|e| Fault::of_edit(step, &e))?,
        };
        // keep the evaluated edit's triangles, names and legacy digest even when replay succeeds
        let output = Arc::new(made);
        let reason = match &edit {
            DirectEdit::Resize(feature, radius) => {
                let unresolved = "no single drill replay reproduces the edited solid";
                let candidate = Self::direct(
                    output.clone(),
                    OpaqueEdit::new(self, edit.clone(), unresolved),
                );
                match kernel::Budget::attempt(|| self.resized_drill(feature, *radius, &candidate)) {
                    Ok(Ok(Some(edited))) => return Ok(edited),
                    Ok(Ok(None)) => return Ok(candidate),
                    Err(Limit::Triangles) if kernel::limit_now().is_none() => {
                        "replaying the drill history exceeded the triangle budget"
                    }
                    Err(limit) => return Err(Fault::of_shape(step, limit.into())),
                    Ok(Err(fault)) if fault.code == FaultCode::OverBudget => return Err(fault),
                    Ok(Err(_)) => "the edited drill could not be replayed on its stock",
                }
            }
            DirectEdit::Push(..) => "the selected faces have no recorded displacement constraint",
            DirectEdit::Move(..) => "the feature has no replayable placement constraint",
            DirectEdit::ChangeEdge(..) => "the finish has no replayable edge reference",
        };
        Ok(Self::direct(output, OpaqueEdit::new(self, edit, reason)))
    }
}

impl DrillRecord {
    pub(crate) fn lower(&self, base: &History, made: &Arc<kernel::Solid>) -> Option<History> {
        // the kernel extends rods into air for the Boolean. Only trim an
        // approach when doing so cannot leave material above the mouth
        let mut rods = self.tool.rods.iter();
        let shaft = rods.next()?;
        let mut history = match self.depth {
            DepthPolicy::Through => {
                History::cut_through(base, vec![rod_of(&self.tool, shaft).ok()?], self.room, made)
            }
            DepthPolicy::Blind(depth) => {
                let shaft = if self.clear_approach {
                    History::primitive(Primitive {
                        kind: cone(self.radius.in_mm(), self.radius.in_mm(), depth.in_mm()),
                        place: Placement::onto(self.tool.mouth),
                    })
                } else {
                    rod_of(&self.tool, shaft).ok()?
                };
                History::cut_blind(base, vec![shaft], self.room, made)
            }
        };
        if !history.is_described() {
            return None;
        }
        let seats = rods
            .map(|rod| rod_of(&self.tool, rod))
            .collect::<std::result::Result<Vec<_>, _>>()
            .ok()?;
        if !seats.is_empty() {
            history = History::cut_blind(&history, seats, self.room, made);
        }
        Some(history)
    }
}

/// One rod of a drill
fn rod_of(
    tool: &kernel::DrillTool,
    rod: &kernel::DrillRod,
) -> std::result::Result<History, ShapeError> {
    let along = tool.mouth.normal().vector() * rod.from;
    let foot = tool.mouth.at(tool.mouth.origin() + along)?;
    Ok(History::primitive(Primitive {
        kind: cone(rod.start_radius, rod.end_radius, rod.to - rod.from),
        place: Placement::onto(foot),
    }))
}

impl Fault {
    fn of_machining(step: &str, e: FeatureError) -> Self {
        use FeatureErrorKind as Kind;
        let plain = |code| Self::new(code, step, e.kind.to_string());
        let fault = match e.kind {
            Kind::BadSize => plain(FaultCode::BadSize),
            Kind::BadAngle => plain(FaultCode::BadAngle),
            Kind::Missed => plain(FaultCode::Missed).hint("put it where the part is"),
            Kind::Backwards => plain(FaultCode::Missed).hint("let the drill move the other way"),
            Kind::Buried => plain(FaultCode::Blocked)
                .hint("put the place on the surface, where the drill enters"),
            Kind::NotFlat => plain(FaultCode::NotFlat).hint("choose one flat face"),
            Kind::SeveralHighest => plain(FaultCode::Several).hint("choose the face"),
            Kind::Mismatch => plain(FaultCode::BadRows),
            Kind::Shape(kind) => {
                let (code, hint) = coded(kind);
                hint.into_iter().fold(plain(code), Self::hint)
            }
        };
        match e.place {
            Some(p) => fault.at(FaultPlace::Space(p.into())),
            None => fault,
        }
    }

    fn of_edit(step: &str, e: &EditError) -> Self {
        let plain = |code, reason: &str| Self::new(code, step, reason);
        let at = |code, reason: &str, p: &kernel::V3| {
            plain(code, reason).at(FaultPlace::Space((*p).into()))
        };
        match e {
            EditError::Shape(e) => Self::of_shape(step, *e),
            EditError::Inspect(e) => {
                let fault = Self::of_inspect(step, *e);
                if e.kind == InspectErrorKind::Several {
                    fault.hint("choose the face itself, or a place away from its edges")
                } else {
                    fault
                }
            }
            EditError::Remove(e) => Self::of_removal(step, e),
            EditError::Edge(e) => Self::of_edge(step, e),
            EditError::BadSize => plain(
                FaultCode::BadSize,
                "a distance or size is zero or not a usable number",
            ),
            EditError::Unchanged => plain(
                FaultCode::BadSize,
                "nothing would change, as every face only slides in itself",
            ),
            EditError::OtherKind => plain(
                FaultCode::OtherFeature,
                "this kind of feature does not have what should change",
            )
            .hint("`features()` tells the kind of each feature"),
            EditError::NotFlat(p) => at(
                FaultCode::NotFlat,
                "the face is neither flat nor the wall of a cylinder",
                p,
            ),
            EditError::Parted(p) => at(
                FaultCode::CannotClose,
                "the faces around a corner go different ways and do not meet anymore",
                p,
            )
            .hint("move the faces beside it too, or by less"),
            EditError::RunsInto(p) => at(
                FaultCode::NoWallRoom,
                "what moves would run into another face or come out of the part",
                p,
            )
            .hint("move it by less, or cut away what is in its way first")
            .hint("to let a blind hole go through, remove it and drill it through"),
            EditError::TooLarge(p) => at(
                FaultCode::NoWallRoom,
                "a face would vanish or run into another one",
                p,
            )
            .hint("use less"),
            EditError::MeetsOther(p) => at(
                FaultCode::NoWallRoom,
                "the hole would start, end or run in something else than before",
                p,
            )
            .hint("keep it on the face that it starts in, or remove it and drill a new one"),
            EditError::SharedEdge(p) => at(
                FaultCode::BadEdge,
                "the edge goes on as one of another face, which would change too",
                p,
            )
            .hint("change that one first"),
        }
    }
}
