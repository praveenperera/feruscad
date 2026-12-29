//! Parts that go together, each placed against the others by mates

mod mating;

use std::fmt;
use std::sync::Arc;

use feruscad_kernel::{
    self as kernel, AssemblyError, ClearanceError, FaceName, MateError, MateFailure, MateGeometry,
    MatePair, MateRule, Placement, PlacementError,
};
use feruscad_units::{Angle, Length};

use crate::digest::{Digested, Digester};
use crate::face::{Edge, Face};
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result};
use crate::group::RigidGroup;
use crate::name::Name;
use crate::parametric::{Dim, ScopeTag};
use crate::part::Part;
use crate::place::{Axis, Move, Plane};
use crate::point::Point3;
use crate::solid::Solid;
pub(crate) use mating::{Mating, Motion, PlacedBy};

/// Parts and groups of parts in their places in the finished object
///
/// Every name in it is unique. A part of a group moves along with the group. Mates give places that
/// nobody has to work out, [`Assembly::check_clearance`] proves that the parts fit together, and
/// [`Assembly::parts`] hands them to a [`Design`](crate::Design)
///
/// Mates can move the parts of a group against each other. Those of a [`RigidGroup`] stay together
#[derive(Clone, Debug)]
pub struct Assembly {
    tree: kernel::Assembly,
    parts: Vec<Part>,
    /// As they were put in, without those inside of others
    rigid: Vec<RigidGroup>,
}

/// A part or a group of an [`Assembly`], with what takes it along
pub(crate) struct Carried<'a> {
    pub(crate) name: &'a str,
    /// From the nearest one up: the topmost rigid group that it is in, or else itself, and then every
    /// group around that
    pub(crate) by: Vec<&'a str>,
}

impl<'a> Carried<'a> {
    /// What moves as one with it
    pub(crate) fn body(&self) -> &'a str {
        self.by[0]
    }
}

impl Assembly {
    /// A group without parts
    pub fn group(name: &str) -> Result<Self> {
        let name = Name::new(name)?;
        Ok(Self {
            tree: kernel::Assembly::new(name.as_str()).map_err(Fault::of_tree)?,
            parts: Vec::new(),
            rigid: Vec::new(),
        })
    }

    /// One part, at the place that it has already
    pub fn of(part: &Part) -> Result<Self> {
        let bodies = part.bodies();
        let solid = match &bodies[..] {
            [only] => only.solid().clone(),
            all => {
                let solids: Vec<Solid> = all.iter().map(|b| b.solid().clone()).collect();
                Solid::join_all(&solids)?
            }
        };
        let group = Self::group(part.name().as_str())?;
        let placed = group.with_place(part.place())?;
        Ok(Self {
            tree: placed.tree.with_shape(solid.0),
            parts: vec![part.clone()],
            rigid: Vec::new(),
        })
    }

    /// The same with a part, or a group with everything in it, that moves along with this one
    pub fn with(mut self, child: Self) -> Result<Self> {
        if self.tree.is_rigid() {
            let reason = "a rigid group is closed, so nothing gets bound to it by the way";
            let fault = Fault::new(
                FaultCode::BadOptions,
                format!("rigid group {}", self.tree.name()),
                reason,
            );
            return Err(fault.hint(
                "put both into an assembly of their own, or the part into the group before it becomes an assembly",
            ));
        }
        self.tree = self.tree.with_child(child.tree).map_err(Fault::of_tree)?;
        self.parts.extend(child.parts);
        self.rigid.extend(child.rigid);
        Ok(self)
    }

    /// The same with a rigid group where it is
    ///
    /// A mate of any part in it, or of the group by its name, moves all of it, and to hold one part
    /// holds the rest
    pub fn with_rigid_group(self, group: &RigidGroup) -> Result<Self> {
        self.with(group.to_assembly()?)
    }

    /// This tree as that of a rigid group
    pub(crate) fn bound_as(self, group: &RigidGroup, place: Placement) -> Self {
        Self {
            tree: self.tree.with_placement(place).with_rigid(),
            parts: self
                .parts
                .iter()
                .map(|part| part.under(group.placed_by()))
                .collect(),
            rigid: vec![group.clone()],
        }
    }

    /// A rigid group at its place in the finished object, such as for a [`Motion`](crate::Motion) after
    /// mates have moved it. One inside of another is found too
    pub fn rigid_group(&self, name: &str) -> Result<RigidGroup> {
        let found = self.rigid.iter().find_map(|own| own.find(name));
        let Some(group) = found else {
            self.place_of(name)?;
            let fault = Fault::new(
                FaultCode::UnknownPart,
                format!("rigid group {name}"),
                "it is in the assembly, and no rigid group",
            );
            return Err(fault.hint("add it with `with_rigid_group` to bind its parts together"));
        };
        group.carried_to(self.place_of(name)?)
    }

    /// The same at another place in the group that it goes into
    pub fn with_place(self, by: impl Into<Move>) -> Result<Self> {
        let place = placement_of(by.into(), self.tree.name())?;
        Ok(Self {
            tree: self.tree.with_placement(place),
            ..self
        })
    }

    /// The parts, each moved to its place in the finished object
    pub fn parts(&self) -> Result<Vec<Part>> {
        let named = |name: &str| self.parts.iter().find(|p| p.name().as_str() == name);
        self.tree
            .walk()
            .filter_map(|v| Some((named(v.node.name())?, v.world)))
            .map(|(part, world)| part.carried_to(Move(world.map())))
            .collect()
    }

    /// Where a part or a group is in the finished object
    pub fn place_of(&self, name: &str) -> Result<Move> {
        self.tree
            .walk()
            .find(|v| v.node.name() == name)
            .map(|v| Move(v.world.map()))
            .ok_or_else(|| self.unknown(name))
    }

    /// Puts every part where the mates want it, whatever their order
    ///
    /// The parts in `held` stay where they are, and so does everything that no mate moves. Where
    /// more than one place is right, a part ends near where it was, so a rough place can choose
    /// between them. Mates that contradict each other are refused, and so are parts that hang
    /// together with nothing that stands still
    ///
    /// A [`RigidGroup`] goes as a whole. Mates that only hold with its parts in other places against
    /// each other are refused with [`FaultCode::Torn`]
    ///
    /// Give the result to [`Design::with_assembly`](crate::Design::with_assembly) as well as its parts
    /// to a design. Then the mates place the parts again after an edit of the parametric model
    pub fn mated(&self, held: &[&str], mates: &[Mate]) -> Result<Mated> {
        let known = |e: MateError| match e {
            MateError::NoSuchNode { node } => self.unknown(&node),
            e => Fault::of_mate("mate", e),
        };
        self.check_scopes(mates).step("mates")?;
        let mut system = self.tree.mates();
        for name in held {
            system = system.fix(name).map_err(known)?;
        }
        for m in mates {
            system = system
                .mate(&m.stays.part, &m.moves.part, m.rule()?)
                .map_err(known)?;
        }
        let solution = system.solve().map_err(Fault::of_mates)?;
        let tree = self.tree.clone().posed(&solution).map_err(Fault::of_tree)?;
        let mating = Mating::new(self, held, mates);
        Ok(Mated {
            assembly: Self {
                tree,
                parts: mating.parts_after(&self.parts),
                rigid: mating.groups_after(&self.rigid),
            },
            solution,
            mating: Arc::new(mating),
        })
    }

    /// Proves that no two parts overlap and that all keep a distance from each other
    ///
    /// The pairs in `touching` may come closer or meet, such as a lid on its rim, but not overlap.
    /// Parts that slide on each other need 0.2 to 0.4 mm when they are printed. The parts are
    /// measured as they print, with the facets of their curves
    ///
    /// The parts of one [`RigidGroup`] may touch each other as if every pair of them were named, and
    /// must not overlap. [`RigidGroup::check_clearance`] asks for gaps between them
    pub fn check_clearance(&self, clearance: Length, touching: &[[&str; 2]]) -> Result<()> {
        let checked = self.tree.check_clearance(clearance.in_mm(), touching);
        checked.map_err(|e| self.clash(e, clearance))
    }

    /// The same, but it does not look at two parts of one [`RigidGroup`] at all
    ///
    /// It is for groups with a part that is pressed into another one and overlaps it on purpose. Every
    /// part is still compared with all that is not in its own group
    pub fn check_inter_group_clearance(
        &self,
        clearance: Length,
        touching: &[[&str; 2]],
    ) -> Result<()> {
        let checked = self
            .tree
            .check_clearance_between_groups(clearance.in_mm(), touching);
        checked.map_err(|e| self.clash(e, clearance))
    }

    fn clash(&self, e: ClearanceError, wanted: Length) -> Fault {
        let reason = e.to_string();
        let (code, [first, second], found, hint) = match e {
            ClearanceError::Collision { first, second, .. } => (
                FaultCode::Overlap,
                [first, second],
                None,
                "move one of the parts, or make room for it in the other one",
            ),
            ClearanceError::TooClose { first, second, gap } => (
                FaultCode::TooClose,
                [first, second],
                Some(Length::mm(gap)),
                "make the gap wider, or name the pair as touching if it is meant to be so close",
            ),
            ClearanceError::Contact { first, second } => (
                FaultCode::TooClose,
                [first, second],
                Some(Length::ZERO),
                "move the parts away from each other, or name the pair as touching",
            ),
            ClearanceError::NoSuchPart { name } => return self.unknown(&name),
            ClearanceError::BadClearance { .. } => {
                let fault = Fault::new(FaultCode::OutOfRange, "clearance", reason);
                return fault.measured(wanted, Length::ZERO);
            }
            ClearanceError::Shape(e) => return Fault::of_shape("assembly", e),
        };
        let fault = Fault::new(code, format!("{first}, {second}"), reason).hint(hint);
        let fault = match self.nearest(&first, &second) {
            Some(place) => fault.at(FaultPlace::Space(place)),
            None => fault,
        };
        match found {
            Some(gap) => fault.measured(gap, wanted),
            None => fault,
        }
    }

    /// The shape of every part where it is in the finished object, with its name
    pub(crate) fn placed(&self) -> Result<Vec<(String, Solid)>> {
        let placed = self.tree.placed_parts();
        let placed = placed.map_err(|e| Fault::of_shape("assembly", e))?;
        let parts = self.parts()?;
        placed
            .into_iter()
            .map(|p| {
                let part = parts
                    .iter()
                    .find(|part| part.name().as_str() == p.name)
                    .ok_or_else(|| self.unknown(&p.name))?;
                Ok((p.name, part.placed_result(p.solid)))
            })
            .collect()
    }

    /// All parts and groups with what takes them along, parents first
    pub(crate) fn carried(&self) -> Vec<Carried<'_>> {
        let mut above: Vec<&str> = Vec::new();
        let carried = self.tree.walk().map(|v| {
            let name = v.node.name();
            above.truncate(v.depth);
            above.push(name);
            let body = v.rigid.unwrap_or(name);
            let by = above.iter().rev().copied().skip_while(|own| *own != body);
            Carried {
                name,
                by: by.collect(),
            }
        });
        carried.collect()
    }

    /// The names of the parts of each rigid group
    pub(crate) fn bound(&self) -> impl Iterator<Item = Vec<&str>> {
        self.rigid.iter().map(RigidGroup::member_names)
    }

    /// Where two parts come closest, on the first one
    fn nearest(&self, first: &str, second: &str) -> Option<Point3> {
        let parts = self.tree.placed_parts().ok()?;
        let named = |name: &str| parts.iter().find(|p| p.name == name);
        let closest = named(first)?
            .solid
            .closest_points(&named(second)?.solid)
            .ok()?;
        Some(closest.first.into())
    }

    pub(crate) fn unknown(&self, name: &str) -> Fault {
        let reason = "the assembly has no part or group with this name";
        let names: Vec<&str> = self.tree.walk().map(|v| v.node.name()).collect();
        Fault::new(FaultCode::UnknownPart, format!("part {name}"), reason)
            .hint(format!("the names are {}", names.join(", ")))
    }
}

/// A move as the place of a part or a group, which has to keep its shape
pub(crate) fn placement_of(by: Move, name: &str) -> Result<Placement> {
    Placement::new(by.0).map_err(|e| {
        let code = match e {
            PlacementError::OutOfReach => FaultCode::OutOfReach,
            PlacementError::NotRigid => FaultCode::BadPlace,
        };
        Fault::new(code, name, e.to_string())
    })
}

/// An assembly with every part where the mates put it
#[derive(Clone, Debug)]
pub struct Mated {
    assembly: Assembly,
    solution: kernel::MateSolution,
    mating: Arc<Mating>,
}

impl Mated {
    /// The parts in their new places
    pub fn assembly(&self) -> &Assembly {
        &self.assembly
    }

    /// The mates that put them there, in the order in which they were given
    pub fn mates(&self) -> &[Mate] {
        self.mating.mates()
    }

    /// The names of the parts and groups that were held
    pub fn held(&self) -> &[String] {
        self.mating.held()
    }

    pub(crate) fn mating(&self) -> &Arc<Mating> {
        &self.mating
    }

    /// In how many independent ways the parts can still move, of six for each. A box on a table has
    /// three: along it, across it and around
    pub fn freedom(&self) -> usize {
        self.solution.freedom()
    }

    /// The same for one part, while the others follow it
    pub fn freedom_of(&self, name: &str) -> Result<usize> {
        let found = self.solution.freedom_of(name);
        found.map_err(|_| self.assembly.unknown(name))
    }
}

/// A flat side, a line or a point of one part, for a mate
///
/// All are as the part is modeled, before it moves to its place
#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    part: String,
    geometry: MateGeometry,
    origin: SeatOrigin,
}

/// How somebody chose a seat, which decides whether a rebuild can find it again
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SeatOrigin {
    Named(FaceName),
    Face,
    Edge,
    Plane,
    Axis,
    Point,
}

impl fmt::Display for SeatOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(face) => write!(f, "the face {face}"),
            Self::Face => f.write_str("a face without a name"),
            Self::Edge => f.write_str("an edge"),
            Self::Plane => f.write_str("a plane in numbers"),
            Self::Axis => f.write_str("an axis in numbers"),
            Self::Point => f.write_str("a point in numbers"),
        }
    }
}

impl Seat {
    /// A plane of a part or a group. It faces away from the material
    pub fn plane(of: &str, plane: Plane) -> Self {
        Self::new(of, MateGeometry::Flat(plane.0), SeatOrigin::Plane)
    }

    /// An axis of a part or a group
    pub fn axis(of: &str, axis: impl Into<Axis>) -> Self {
        Self::new(of, MateGeometry::Line(axis.into().into()), SeatOrigin::Axis)
    }

    /// A point of a part or a group
    pub fn point(of: &str, at: impl Into<Point3>) -> Self {
        Self::new(of, MateGeometry::Point(at.into().into()), SeatOrigin::Point)
    }

    /// The same as [`face`](Self::face) for a face by its name, which finds it again after an edit
    ///
    /// Only mates between two such seats go into a [parametric model](crate::Design::to_parametric). In
    /// a part of several bodies the name has to belong to one of them
    pub fn named_face(of: &Part, face: &FaceName) -> Result<Self> {
        let subject = format!("part {}", of.name());
        let bodies = of.bodies();
        let mut found = Vec::new();
        let mut lost = None;
        for body in &bodies {
            match body.solid().named_faces(face) {
                Ok(faces) => found.push((body.solid().kernel(), faces)),
                Err(fault) => lost = lost.or(Some(fault)),
            }
        }
        let [(solid, faces)] = &found[..] else {
            return Err(match lost {
                Some(fault) if found.is_empty() => fault.about(subject),
                _ => Fault::new(
                    FaultCode::BadMate,
                    subject,
                    format!("{} of its bodies have the face {face}", found.len()),
                )
                .hint("give the features of each body names of their own"),
            });
        };
        let geometry = solid.mate_faces(&faces.0);
        let geometry = geometry.map_err(|e| Fault::of_mate(&subject, e))?;
        let origin = SeatOrigin::Named(face.clone());
        Ok(Self::new(of.name().as_str(), geometry, origin))
    }

    /// The plane of a flat face, or the axis of a round one, which runs to the positive side of the
    /// world axis that it follows most
    pub fn face(of: &Part, face: &Face) -> Result<Self> {
        let chosen = face.kernel().chosen();
        Self::found(of, SeatOrigin::Face, |s| s.mate_faces(&chosen))
    }

    /// The line of a straight edge, or the axis of a round one, which runs to the positive side of
    /// the world axis that it follows most
    pub fn edge(of: &Part, edge: &Edge) -> Result<Self> {
        let chosen = edge.kernel().chosen();
        Self::found(of, SeatOrigin::Edge, |s| s.mate_edges(&chosen))
    }

    fn new(of: &str, geometry: MateGeometry, origin: SeatOrigin) -> Self {
        Self {
            part: of.into(),
            geometry,
            origin,
        }
    }

    /// The name of its part or group
    pub(crate) fn part(&self) -> &str {
        &self.part
    }

    pub(crate) fn origin(&self) -> &SeatOrigin {
        &self.origin
    }

    /// Looks at each body, since a face only fits the solid that it was found on
    fn found(
        of: &Part,
        origin: SeatOrigin,
        read: impl Fn(&kernel::Solid) -> std::result::Result<MateGeometry, MateError>,
    ) -> Result<Self> {
        let is_foreign = |r: &std::result::Result<_, MateError>| matches!(r, Err(MateError::Shape(e)) if e.kind == kernel::ShapeErrorKind::WrongSolid);
        let bodies = of.bodies();
        let mut answers = bodies.iter().map(|b| read(b.solid().kernel()));
        let first = answers.next().expect("a part has a body");
        let answer = if is_foreign(&first) {
            answers.find(|r| !is_foreign(r)).unwrap_or(first)
        } else {
            first
        };
        let name = of.name().as_str();
        let geometry = answer.map_err(|e| Fault::of_mate(&format!("part {name}"), e))?;
        Ok(Self::new(name, geometry, origin))
    }
}

/// What holds between two parts of an assembly. The first one stays, and the second one goes to it
#[derive(Clone, Debug, PartialEq)]
pub struct Mate {
    stays: Seat,
    moves: Seat,
    relation: Relation,
}

/// What a mate asks of its two seats
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Relation {
    Coincident,
    Concentric,
    Distance(Dim<Length>),
    Angle(Dim<Angle>),
}

impl Mate {
    /// Two planes lie in each other and face the same or opposite ways, whichever is nearer. Two
    /// axes run along each other, and a point lies on its partner
    pub fn coincident(stays: &Seat, moves: &Seat) -> Result<Self> {
        Self::new(stays, moves, Relation::Coincident)
    }

    /// The axis of the second part runs along that of the first one
    pub fn concentric(stays: &Seat, moves: &Seat) -> Result<Self> {
        Self::new(stays, moves, Relation::Concentric)
    }

    /// A gap between two seats, along the way that a plane faces. Behind a plane it is negative
    pub fn distance(stays: &Seat, moves: &Seat, gap: Length) -> Result<Self> {
        Self::distance_dim(stays, moves, gap)
    }

    /// The same with a gap that can be a formula
    pub fn distance_dim(stays: &Seat, moves: &Seat, gap: impl Into<Dim<Length>>) -> Result<Self> {
        Self::new(stays, moves, Relation::Distance(gap.into()))
    }

    /// The angle between the ways that two planes face
    pub fn angle(stays: &Seat, moves: &Seat, angle: Angle) -> Result<Self> {
        Self::angle_dim(stays, moves, angle)
    }

    /// The same with an angle that can be a formula
    pub fn angle_dim(stays: &Seat, moves: &Seat, angle: impl Into<Dim<Angle>>) -> Result<Self> {
        Self::new(stays, moves, Relation::Angle(angle.into()))
    }

    fn new(stays: &Seat, moves: &Seat, relation: Relation) -> Result<Self> {
        let made = Self {
            stays: stays.clone(),
            moves: moves.clone(),
            relation,
        };
        made.tag().unmixed().step(&between(stays, moves))?;
        made.rule()?;
        Ok(made)
    }

    pub(crate) fn stays(&self) -> &Seat {
        &self.stays
    }

    pub(crate) fn moves(&self) -> &Seat {
        &self.moves
    }

    pub(crate) fn relation(&self) -> &Relation {
        &self.relation
    }

    /// The scope of the parameters in its size
    pub(crate) fn tag(&self) -> ScopeTag {
        match &self.relation {
            Relation::Coincident | Relation::Concentric => ScopeTag::Literal,
            Relation::Distance(gap) => gap.tag(),
            Relation::Angle(angle) => angle.tag(),
        }
    }

    /// The same for the solver, with the sizes of now
    fn rule(&self) -> Result<MateRule> {
        let Self {
            stays,
            moves,
            relation,
        } = self;
        let pair = pair_of(stays, moves)?;
        Ok(match (relation, pair) {
            (Relation::Coincident, pair) => MateRule::Coincident(pair),
            (Relation::Concentric, MatePair::AxisAxis { stays, moves }) => {
                MateRule::Concentric { stays, moves }
            }
            (Relation::Concentric, _) => {
                return Err(not_a_pair(stays, moves, "is between two axes"));
            }
            (Relation::Distance(gap), pair) => MateRule::Distance {
                pair,
                gap: gap.value().in_mm(),
            },
            (Relation::Angle(angle), MatePair::PlanePlane { stays, moves }) => MateRule::Angle {
                stays,
                moves,
                degrees: angle.value().in_degrees(),
            },
            (Relation::Angle(_), _) => {
                return Err(not_a_pair(stays, moves, "is between two planes"));
            }
        })
    }
}

impl Relation {
    /// Its name in a parametric model
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Coincident => "coincident",
            Self::Concentric => "concentric",
            Self::Distance(_) => "distance",
            Self::Angle(_) => "angle",
        }
    }
}

impl Digested for Seat {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            part,
            geometry,
            origin,
        } = self;
        d.text(part);
        match geometry {
            MateGeometry::Flat(plane) => {
                d.text("flat");
                Plane(*plane).digest_into(d);
            }
            MateGeometry::Line(axis) => {
                d.text("line");
                Axis::from(*axis).digest_into(d);
            }
            MateGeometry::Point(at) => {
                d.text("point");
                at.digest_into(d);
            }
        }
        match origin {
            SeatOrigin::Named(face) => {
                d.text("named face");
                d.text(&face.to_string());
            }
            SeatOrigin::Face => d.text("face"),
            SeatOrigin::Edge => d.text("edge"),
            SeatOrigin::Plane => d.text("plane"),
            SeatOrigin::Axis => d.text("axis"),
            SeatOrigin::Point => d.text("point"),
        }
    }
}

impl Digested for Mate {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            stays,
            moves,
            relation,
        } = self;
        d.all(&[stays, moves]);
        d.text(relation.as_str());
        match relation {
            Relation::Coincident | Relation::Concentric => {}
            Relation::Distance(gap) => gap.digest_into(d),
            Relation::Angle(angle) => angle.digest_into(d),
        }
    }
}

fn between(stays: &Seat, moves: &Seat) -> String {
    format!("mate of {} and {}", stays.part, moves.part)
}

fn pair_of(stays: &Seat, moves: &Seat) -> Result<MatePair> {
    let pair = MatePair::new(stays.geometry, moves.geometry);
    pair.map_err(|e| Fault::of_mate(&between(stays, moves), e))
}

fn not_a_pair(stays: &Seat, moves: &Seat, why: &str) -> Fault {
    Fault::new(
        FaultCode::BadMate,
        between(stays, moves),
        format!("this mate {why}"),
    )
}

impl Fault {
    fn of_tree(e: AssemblyError) -> Self {
        let (code, name) = match &e {
            AssemblyError::BadName { name } => (FaultCode::BadName, name),
            AssemblyError::DuplicateName { name } => (FaultCode::NameTaken, name),
            AssemblyError::NoSuchNode { name } => (FaultCode::UnknownPart, name),
        };
        Self::new(code, format!("part {name}"), e.to_string())
    }

    fn of_mate(step: &str, e: MateError) -> Self {
        let reason = e.to_string();
        match e {
            MateError::NoSuchNode { .. } => Self::new(FaultCode::UnknownPart, step, reason),
            MateError::SameNode { .. } => Self::new(FaultCode::BadMate, step, reason),
            MateError::OutOfReach => Self::new(FaultCode::OutOfReach, step, reason),
            MateError::NegativeDistance { distance } => {
                Self::new(FaultCode::OutOfRange, step, reason)
                    .measured(Length::mm(distance), Length::mm(-distance))
            }
            MateError::PlaneWithAxis => Self::new(FaultCode::BadMate, step, reason)
                .hint("mate the axis with the axis of a round face or edge of the other part"),
            MateError::NoPlaneOrAxis => Self::new(FaultCode::BadMate, step, reason)
                .hint("give a plane, an axis or a point of your own, such as with `Seat::axis`"),
            MateError::Shape(e) => Self::of_shape(step, e),
        }
    }

    fn of_mates(e: MateFailure) -> Self {
        let reason = e.to_string();
        match e {
            MateFailure::NoMates => Self::new(FaultCode::EmptyList, "mates", reason),
            MateFailure::Unanchored { nodes } => {
                Self::new(FaultCode::Loose, nodes.join(", "), reason)
                    .hint("hold one of them, or mate one with a part that is held")
            }
            MateFailure::OwnChild { stays, moves } => {
                Self::new(FaultCode::BadMate, format!("{stays}, {moves}"), reason)
                    .hint("take the part out of its group, or turn the mate around")
            }
            MateFailure::Conflict { stays, moves, .. } => {
                Self::new(FaultCode::Conflict, format!("{stays}, {moves}"), reason)
                    .hint("take one of the mates of these parts out, or change its distance")
                    .hint("if all of them can hold, place the parts nearer to where they belong")
            }
            MateFailure::Torn { nodes, .. } => {
                Self::new(FaultCode::Torn, nodes.join(", "), reason)
                    .hint("take out the mates of all but one of them, or let the mates agree with their places in the group")
            }
            MateFailure::TooFar { node } => Self::new(FaultCode::OutOfReach, node, reason)
                .hint("turn faces that are nearly parallel so that they cross closer by"),
            MateFailure::Shape(e) => Self::of_shape("mates", e),
        }
    }
}
