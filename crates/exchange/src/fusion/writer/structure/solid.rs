//! The solid after each step of a timeline, and the stream that holds all of them
//!
//! Such a stream stores the last solid in full, and for each step what it added, changed and took
//! away. Faces have names that say which step made them and from what. The names stay the same when
//! a size changes, so everything that hangs on a face can be found again by them

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::trig::atan2;

use super::super::tolerance::SPECK_CM;
use super::kernel::{
    BODY_TAG, COEDGE_EDGE, Entity, Head, NextFreeTag, Revision, Stream, TextWidth, Token, name,
    values,
};
use super::spline::Smooth;

/// The state of a file before its first step
pub const FIRST_STATE: i64 = 2;

/// The tolerances that all files from Fusion state, in cm and as a sine
const TOLERANCES: [f64; 2] = [1e-6, 1e-10];

const TAG: &str = "generic_tag_attrib_def";
const SKETCH_LINK: &str = "sketch_attrib_def";

/// Which step made a face, and what it made it from
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FaceName {
    /// The part within the step: `1` and `2` for the ends of an extrusion, then its sides
    token: String,
    /// The lasting number of the step
    maker: i64,
    /// The lasting numbers of the combinations that took the face over from another body
    through: Vec<i64>,
}

impl FaceName {
    /// A part of a step
    pub fn new(token: impl ToString, step: u64) -> Result<Self> {
        Ok(Self {
            token: token.to_string(),
            maker: step.try_into()?,
            through: Vec::new(),
        })
    }

    /// The same part after a combination used its body up
    pub fn taken_over(&self, combination: u64) -> Result<Self> {
        let mut name = self.clone();
        name.through.push(combination.try_into()?);
        Ok(name)
    }

    /// The part, if a step made it on the body that still has it
    pub fn part_of(&self, step: u64) -> Option<&str> {
        let is_own = u64::try_from(self.maker) == Ok(step) && self.through.is_empty();
        is_own.then_some(&self.token)
    }

    /// How long the body that has it now has had it: first by how many bodies it was taken over from
    /// others, then by the step that made it
    pub fn age(&self) -> (usize, i64) {
        (self.through.len(), self.maker)
    }

    /// The values that state it in an attribute
    fn tokens(&self) -> Result<Vec<Token>> {
        let mut out = vec![
            Token::Int(self.token.len().try_into()?),
            text(&self.token),
            Token::Int(0),
            Token::Int((1 + self.through.len()).try_into()?),
            Token::Int(self.maker),
        ];
        out.extend(self.through.iter().map(|&step| Token::Int(step)));
        out.push(Token::Int(0));
        Ok(out)
    }

    /// Reads the first name of an attribute, and gives the values behind it
    fn read(values: &[Token]) -> Result<(Self, &[Token])> {
        let [
            Token::Int(_),
            Token::Text(_, token),
            _,
            Token::Int(count),
            rest @ ..,
        ] = values
        else {
            bail!("{values:?} is no name of a face");
        };
        let count = usize::try_from(*count)?;
        ensure!(rest.len() > count, "the name of a face ends too early");
        let steps = rest[..count].iter().map(|step| match step {
            Token::Int(step) => Ok(*step),
            other => bail!("{other:?} is no step"),
        });
        let mut steps = steps.collect::<Result<Vec<_>>>()?.into_iter();
        let name = Self {
            token: String::from_utf8(token.clone())?,
            maker: steps.next().ok_or_eyre("a face was made by no step")?,
            through: steps.collect(),
        };
        Ok((name, &rest[count + 1..]))
    }
}

/// All names of a face. One that lies flush with others that it grew together with has theirs too,
/// after its own
pub type FaceNames = Vec<FaceName>;

/// The shape of a face, in cm
#[derive(Clone, Debug, PartialEq)]
pub enum Surface {
    /// Flat
    Plane {
        /// A place on it
        at: [f64; 3],
        /// The way out of the material
        normal: [f64; 3],
    },
    /// Round with one radius
    Cylinder {
        /// A place on its axis
        at: [f64; 3],
        /// The direction of the axis
        axis: [f64; 3],
        /// Its radius
        radius: f64,
        /// Whether the material is around it
        is_hollow: bool,
    },
    /// Round with a radius that grows along the axis
    Cone {
        /// A place on its axis
        at: [f64; 3],
        /// The direction of the axis in which the radius grows
        axis: [f64; 3],
        /// Its radius at that place
        radius: f64,
        /// The angle between the axis and the side, from 0 to 90
        degrees: f64,
        /// Whether the material is around it
        is_hollow: bool,
    },
    /// A part of a ball
    Sphere {
        /// Its middle
        at: [f64; 3],
        /// Its radius
        radius: f64,
        /// Whether the material is around it
        is_hollow: bool,
    },
    /// A part of a ring
    Torus {
        /// Its middle
        at: [f64; 3],
        /// The direction of the axis
        axis: [f64; 3],
        /// The radius of the circle in the middle of the tube
        ring: f64,
        /// The radius of the tube
        tube: f64,
        /// Whether the material is around it
        is_hollow: bool,
    },
    /// A smooth patch between its corners
    Spline,
    /// Anything else, by the name of its kind
    Other(String),
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn is_near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < SPECK_CM)
}

/// An edge by the faces around it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedEdge {
    /// The faces beside it, counterclockwise as seen from its end
    pub sides: [FaceName; 2],
    /// The faces where it starts and ends
    pub ends: [FaceName; 2],
}

/// One body with its names
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    /// The first is the head of the kernel, and references are places in this list
    entities: Vec<Entity>,
}

fn is_named(entity: &[Token], wanted: &str) -> bool {
    name(entity) == wanted
}

fn value_mut(entity: &mut Entity, place: usize) -> Result<&mut Token> {
    let names = entity.len() - values(entity).len();
    entity
        .get_mut(names + place)
        .ok_or_eyre("an entity is too short")
}

/// The entity that a value names, or nothing for a null reference
fn to(entity: &[Token], place: usize) -> Result<Option<usize>> {
    match values(entity).get(place) {
        Some(Token::Ref(-1)) => Ok(None),
        Some(Token::Ref(id)) => Ok(Some(usize::try_from(*id)?)),
        other => bail!("{} has {other:?} at {place}", name(entity)),
    }
}

fn text(value: &str) -> Token {
    Token::Text(TextWidth::One, value.as_bytes().to_vec())
}

fn reference(id: Option<usize>) -> Result<Token> {
    Ok(Token::Ref(id.map_or(Ok(-1), i64::try_from)?))
}

// where the values of topology stand
const ATTRIBUTE: usize = 0;
const NEXT: usize = 3;
const BODY_LUMP: usize = 3;
const LUMP_SHELL: usize = 4;
const SHELL_FACE: usize = 5;
const FACE_LOOP: usize = 4;
const FACE_SURFACE: usize = 7;
const LOOP_COEDGE: usize = 4;
const COEDGE_SENSE: usize = 7;
const COEDGE_PCURVE: usize = 10;
const EDGE_VERTICES: [usize; 2] = [3, 5];
const EDGE_CURVE: usize = 8;
const EDGE_SENSE: usize = 9;
const VERTEX_POINT: usize = 5;

/// A face beside an edge with its names
type Side = (usize, FaceNames);

/// A use of an edge by the names of its own face and of the one behind the edge
type NamedUse = ([FaceNames; 2], usize);

/// Whether a face still has all of its earlier names
fn is_kept(now: &FaceNames, before: &FaceNames) -> bool {
    before.iter().all(|name| now.contains(name))
}

/// The uses of edges by the names on both sides
struct Uses<'a> {
    all: &'a [NamedUse],
    places: HashMap<[&'a FaceName; 2], Vec<usize>>,
}

impl<'a> Uses<'a> {
    fn of(all: &'a [NamedUse]) -> Self {
        let mut places: HashMap<_, Vec<_>> = HashMap::new();
        for (place, ([own, behind], _)) in all.iter().enumerate() {
            for name in own {
                for other in behind {
                    places.entry([name, other]).or_default().push(place);
                }
            }
        }
        Self { all, places }
    }

    /// The use between two faces that still have all of these names, unless there are more
    fn only(&self, [own, behind]: &[FaceNames; 2]) -> Option<usize> {
        let places = self.places.get(&[own.first()?, behind.first()?])?;
        let uses = places.iter().map(|&place| &self.all[place]);
        let mut found = uses.filter(|([a, b], _)| is_kept(a, own) && is_kept(b, behind));
        let (_, first) = found.next()?;
        found.next().is_none().then_some(*first)
    }
}

impl Solid {
    /// The bodies that are there after the last step of a stream, with the names that they have
    pub fn named(stream: &Stream) -> Result<Vec<Self>> {
        let mut stream = stream.clone();
        stream.link_edges_to_uses()?;
        stream.entities.truncate(stream.active());
        let mut whole = Self {
            entities: stream.entities,
        };
        whole.drop_ball_seams()?;
        let bodies: Vec<_> = whole.all("body").collect();
        ensure!(!bodies.is_empty(), "the stream has no body");
        bodies.into_iter().map(|body| whole.part(body)).collect()
    }

    /// The only body of a stream, without the names and links that it has
    pub fn bare(stream: &Stream) -> Result<Self> {
        match Self::named(stream)?.as_slice() {
            [one] => one
                .without_names()?
                .with_smooth_faces(stream.head.revision()),
            all => bail!("one body is expected, and {} are there", all.len()),
        }
    }

    /// Takes the loops of whole balls away, and says whether there were any
    ///
    /// Fusion 2707.1.38 stores a whole ball without a loop. With a seam in its place, the body opens
    /// with another volume
    fn drop_ball_seams(&mut self) -> Result<bool> {
        let seamed = self.seamed_balls()?;
        for &face in &seamed {
            *value_mut(&mut self.entities[face], FACE_LOOP)? = Token::Ref(-1);
        }
        Ok(!seamed.is_empty())
    }

    /// The faces of whole balls that have a loop
    fn seamed_balls(&self) -> Result<Vec<usize>> {
        let mut seamed = Vec::new();
        for face in self.all("face").collect::<Vec<_>>() {
            if !matches!(self.surface(face)?, Surface::Sphere { .. }) {
                continue;
            }
            // a seam runs over the face and back, and a rim belongs to another face too
            let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
            for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
                *uses.entry(self.follow(coedge, COEDGE_EDGE)?).or_default() += 1;
            }
            if !uses.is_empty() && uses.values().all(|&count| count == 2) {
                seamed.push(face);
            }
        }
        Ok(seamed)
    }

    /// Gives the free-form faces of finished bodies the form that Fusion opens, in the stream of a file
    /// that no timeline made
    pub fn smooth(stream: &mut Stream) -> Result<()> {
        let end = stream.active();
        let tail = stream.entities.split_off(end);
        let is_loose = |entity: &Entity| entity.iter().all(|value| !names_beyond(value, end));
        ensure!(
            stream.entities.iter().chain(&tail).all(is_loose),
            "a solid names its history"
        );
        let whole = Self {
            entities: std::mem::take(&mut stream.entities),
        };
        stream.entities = whole.with_smooth_faces(stream.head.revision())?.entities;
        let added = end..stream.entities.len();
        stream.entities.extend(tail);
        stream.tell_made(added)?;
        Ok(())
    }

    /// Everything that a body leads to, behind the head of the kernel
    fn part(&self, body: usize) -> Result<Self> {
        self.reached_from(vec![body])
    }

    fn reached_from(&self, left: Vec<usize>) -> Result<Self> {
        self.only(&self.reached(left)?)
    }

    /// The head of the kernel and everything that these entities lead to
    fn reached(&self, mut left: Vec<usize>) -> Result<BTreeSet<usize>> {
        let mut found = BTreeSet::from([0]);
        while let Some(next) = left.pop() {
            if !found.insert(next) {
                continue;
            }
            for value in self.entities.get(next).ok_or_eyre("a loose reference")? {
                if let Token::Ref(id @ 0..) = value {
                    left.push(usize::try_from(*id)?);
                }
            }
        }
        Ok(found)
    }

    /// The entities with these numbers, which only lead to each other
    fn only(&self, kept: &BTreeSet<usize>) -> Result<Self> {
        let places: Vec<usize> = kept.iter().copied().collect();
        let place = |old: usize| {
            let new = places.binary_search(&old);
            new.ok().ok_or_eyre("a loose reference")
        };
        let entities = kept.iter().map(|&id| moved(&self.entities[id], place));
        Ok(Self {
            entities: entities.collect::<Result<_>>()?,
        })
    }

    /// The first lasting number of the step that made the body, which its attributes state
    fn is_of(&self, step: u64) -> Result<bool> {
        let body = self.all("body").next().ok_or_eyre("no body")?;
        let step = text(&step.to_string());
        let mut attributes = self.attributes(body)?.into_iter();
        Ok(attributes.any(|attribute| self.entities[attribute].contains(&step)))
    }

    /// Takes the body that a step made out of a list
    pub fn take(bodies: &mut Vec<Self>, step: u64) -> Result<Self> {
        for place in 0..bodies.len() {
            if bodies[place].is_of(step)? {
                return Ok(bodies.remove(place));
            }
        }
        bail!("no body is named after step {step}")
    }

    /// Stores each smooth face the way that Fusion opens it
    fn with_smooth_faces(mut self, revision: Revision) -> Result<Self> {
        // faces that lie on the same surface share it
        let mut smooth = BTreeMap::new();
        for face in self.all("face").collect::<Vec<_>>() {
            let place = self.follow(face, FACE_SURFACE)?;
            if let Entry::Vacant(free) = smooth.entry(place)
                && let Some(surface) = Smooth::read(&self.entities[place], revision)?
            {
                free.insert(surface);
            }
            let Some(surface) = smooth.get(&place) else {
                continue;
            };
            for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
                let Some(Token::Is(is_reversed)) = values(&self.entities[coedge]).get(COEDGE_SENSE)
                else {
                    bail!("coedge {coedge} has no sense");
                };
                let edge = self.follow(coedge, COEDGE_EDGE)?;
                let ends = EDGE_VERTICES.map(|at| values(&self.entities[edge]).get(at + 1));
                let [Some(Token::Real(from)), Some(Token::Real(to))] = ends else {
                    bail!("edge {edge} has the range {ends:?}");
                };
                ensure!(
                    values(&self.entities[edge]).get(EDGE_SENSE) == Some(&Token::Is(false)),
                    "edge {edge} runs against its curve"
                );
                let curve = &self.entities[self.follow(edge, EDGE_CURVE)?];
                let curve = surface.pcurve(curve, [*from, *to], *is_reversed)?;
                let number = reference(Some(self.entities.len()))?;
                *value_mut(&mut self.entities[coedge], COEDGE_PCURVE)? = number;
                self.entities.push(curve);
            }
        }
        for (place, surface) in smooth {
            self.entities[place] = surface.entity(&self.entities[place]);
        }
        Ok(self)
    }

    fn without_names(&self) -> Result<Self> {
        let mut entities = self.entities.clone();
        let is_attribute = |e: &Entity| name(e).ends_with("attrib");
        let mut places = Vec::with_capacity(entities.len());
        let mut kept = 0;
        for entity in &entities {
            places.push((!is_attribute(entity)).then_some(kept));
            kept += usize::from(!is_attribute(entity));
        }
        entities.retain(|e| !is_attribute(e));
        for entity in &mut entities {
            for value in entity.iter_mut() {
                if let Token::Ref(id) = value
                    && *id >= 0
                {
                    let place = places
                        .get(usize::try_from(*id)?)
                        .ok_or_eyre("a loose reference")?;
                    *value = reference(*place)?;
                }
            }
        }
        Ok(Self { entities })
    }

    fn all<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = usize> + 'a {
        let entities = self.entities.iter().enumerate();
        entities
            .filter(move |(_, e)| is_named(e, kind))
            .map(|(place, _)| place)
    }

    fn follow(&self, from: usize, place: usize) -> Result<usize> {
        to(&self.entities[from], place)?.ok_or_eyre("a part of the solid is missing")
    }

    /// The entities of a chain, such as all faces of a shell
    fn chain(&self, first: usize) -> Result<Vec<usize>> {
        let mut all = vec![first];
        while let Some(next) = to(&self.entities[all[all.len() - 1]], NEXT)? {
            ensure!(!all.contains(&next), "a chain has no end");
            all.push(next);
        }
        Ok(all)
    }

    /// The uses of edges around a face, loop by loop. Only a whole ball has none
    fn coedges(&self, face: usize) -> Result<Vec<(usize, Vec<usize>)>> {
        let mut loops = Vec::new();
        let Some(first) = to(&self.entities[face], FACE_LOOP)? else {
            let surface = self.surface(face)?;
            ensure!(
                matches!(surface, Surface::Sphere { .. }),
                "face {face} has no loop on {surface:?}"
            );
            return Ok(loops);
        };
        for ring in self.chain(first)? {
            let first = self.follow(ring, LOOP_COEDGE)?;
            let mut all = vec![first];
            loop {
                let next = self.follow(all[all.len() - 1], NEXT)?;
                if next == first {
                    break;
                }
                ensure!(!all.contains(&next), "a loop does not close");
                all.push(next);
            }
            loops.push((ring, all));
        }
        Ok(loops)
    }

    /// Its faces with their shapes
    pub fn faces(&self) -> Result<Vec<(usize, Surface)>> {
        self.all("face")
            .map(|face| Ok((face, self.surface(face)?)))
            .collect()
    }

    fn surface(&self, face: usize) -> Result<Surface> {
        let surface = &self.entities[self.follow(face, FACE_SURFACE)?];
        let kind = name(surface);
        // the sense says whether the face looks against the normal of its surface
        let is_turned = match values(&self.entities[face]).get(FACE_SURFACE + 1) {
            Some(Token::Is(is_turned)) => *is_turned,
            other => bail!("face {face} has the sense {other:?}"),
        };
        Ok(match (kind.as_str(), &values(surface)[3..]) {
            ("plane-surface", [Token::Place(at), Token::Way(normal), ..]) => {
                let sign = if is_turned { -1.0 } else { 1.0 };
                Surface::Plane {
                    at: *at,
                    normal: normal.map(|x| sign * x),
                }
            }
            (
                "cone-surface",
                [
                    Token::Place(at),
                    Token::Way(axis),
                    Token::Way(_),
                    Token::Real(_),
                    _,
                    _,
                    // a sine of 0 makes a cylinder of a cone
                    Token::Real(0.0),
                    Token::Real(_),
                    Token::Real(radius),
                    ..,
                ],
            ) => Surface::Cylinder {
                at: *at,
                axis: *axis,
                radius: radius.abs(),
                is_hollow: is_turned != (*radius < 0.0),
            },
            (
                "cone-surface",
                [
                    Token::Place(at),
                    Token::Way(axis),
                    Token::Way(_),
                    Token::Real(1.0),
                    _,
                    _,
                    Token::Real(sine),
                    Token::Real(cosine),
                    Token::Real(radius @ 0.0..),
                    ..,
                ],
            ) => {
                let grows = (sine * cosine).signum();
                Surface::Cone {
                    at: *at,
                    axis: axis.map(|x| grows * x),
                    radius: *radius,
                    degrees: atan2(sine.abs(), cosine.abs()).to_degrees(),
                    is_hollow: is_turned != (*cosine < 0.0),
                }
            }
            ("sphere-surface", [Token::Place(at), Token::Real(radius), ..]) => Surface::Sphere {
                at: *at,
                radius: radius.abs(),
                is_hollow: is_turned != (*radius < 0.0),
            },
            (
                "torus-surface",
                [
                    Token::Place(at),
                    Token::Way(axis),
                    Token::Real(ring @ 0.0..),
                    Token::Real(tube),
                    ..,
                ],
            ) => Surface::Torus {
                at: *at,
                axis: *axis,
                ring: *ring,
                tube: tube.abs(),
                is_hollow: is_turned != (*tube < 0.0),
            },
            ("spline-surface", _) => Surface::Spline,
            _ => Surface::Other(kind),
        })
    }

    /// Every corner around a face once, in cm. A round rim has one too, where its edge starts
    pub fn corners(&self, face: usize) -> Result<Vec<[f64; 3]>> {
        let mut vertices = BTreeSet::new();
        for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
            let edge = self.follow(coedge, COEDGE_EDGE)?;
            for at in EDGE_VERTICES {
                vertices.insert(self.follow(edge, at)?);
            }
        }
        vertices.into_iter().map(|at| self.place(at)).collect()
    }

    /// Where a vertex is
    fn place(&self, vertex: usize) -> Result<[f64; 3]> {
        let point = &self.entities[self.follow(vertex, VERTEX_POINT)?];
        match values(point).last() {
            Some(Token::Place(at)) => Ok(*at),
            other => bail!("a point has {other:?}"),
        }
    }

    /// Hangs an attribute on an entity, after those that it has
    fn attach(&mut self, owner: usize, family: &[Token]) -> Result<()> {
        let kind = [
            Token::Base("ATTRIB_CUSTOM".to_owned()),
            Token::Name("attrib".to_owned()),
        ];
        self.attach_as(owner, &kind, family)
    }

    fn attach_as(&mut self, owner: usize, kind: &[Token], family: &[Token]) -> Result<()> {
        let number = self.entities.len();
        let mut last = to(&self.entities[owner], ATTRIBUTE)?;
        while let Some(next) = last
            .map(|l| to(&self.entities[l], 2))
            .transpose()?
            .flatten()
        {
            last = Some(next);
        }
        match last {
            Some(last) => *value_mut(&mut self.entities[last], 2)? = reference(Some(number))?,
            None => {
                *value_mut(&mut self.entities[owner], ATTRIBUTE)? = reference(Some(number))?;
            }
        }
        let mut attribute = kind.to_vec();
        attribute.extend([
            Token::Ref(-1),
            Token::Int(-1),
            Token::Ref(-1),
            reference(last)?,
            reference(Some(owner))?,
        ]);
        attribute.extend_from_slice(family);
        self.entities.push(attribute);
        Ok(())
    }

    fn attributes(&self, owner: usize) -> Result<Vec<usize>> {
        let mut all = Vec::new();
        let mut next = to(&self.entities[owner], ATTRIBUTE)?;
        while let Some(attribute) = next {
            ensure!(
                !all.contains(&attribute),
                "a chain of attributes has no end"
            );
            all.push(attribute);
            next = to(&self.entities[attribute], 2)?;
        }
        Ok(all)
    }

    /// Names a face
    pub fn name_face(&mut self, face: usize, names: &[FaceName]) -> Result<()> {
        ensure!(!names.is_empty(), "a face needs a name");
        ensure!(
            self.face_names(face)?.is_empty(),
            "face {face} has a name already"
        );
        let mut family = vec![
            text(TAG),
            Token::Int(3),
            Token::Int(3),
            Token::Int(-1),
            text(&format!("{TAG} ")),
            Token::Int(names.len().try_into()?),
        ];
        for name in names {
            family.extend(name.tokens()?);
        }
        self.attach(face, &family)
    }

    /// Sets the key of the body in the step that made it, which has to be the one that the design
    /// states
    pub fn key_body(&mut self, step: u64, key: u32) -> Result<()> {
        let body = self.all("body").next().ok_or_eyre("no body")?;
        let step = text(&step.to_string());
        for attribute in self.attributes(body)? {
            let entity = &mut self.entities[attribute];
            let head = entity.len() - values(entity).len();
            // the head of an attribute has five values, then come its family and six more
            if let Some([family, .., own, old]) = entity.get_mut(head + 5..head + 14)
                && *family == text(TAG)
                && *own == step
            {
                *old = Token::Int(key.into());
                return Ok(());
            }
        }
        bail!("the body is not named after the step")
    }

    /// A stream with some bodies alone, without steps, names and links
    pub fn plain<'a>(bodies: impl IntoIterator<Item = &'a Self>, head: &Head) -> Result<Stream> {
        let bare = bodies.into_iter().map(Self::without_names);
        let mut entities = Joined::of(&bare.collect::<Result<Vec<_>>>()?)?.entities;
        entities.push(ending(["End", "of", "ASM"], "data"));
        let head = Head {
            flags: head.flags & !1,
            ..checked(head, &entities)?
        };
        Ok(Stream { head, entities })
    }

    /// Links the edges that a wall has at a height, in cm, to the curve of a sketch there. The face
    /// behind such an edge only gets a link when the same step made it, as the references have it
    pub fn link_edges(&mut self, wall: &FaceName, height: f64, curve: u64) -> Result<()> {
        let link = format!("{curve} 0 0 0 1 1");
        let family = [
            text(SKETCH_LINK),
            Token::Int(1),
            Token::Int(1),
            Token::Int(3),
            text(&link),
        ];
        for (edge, faces) in self.sides()? {
            let is_beside = |side: &Side| side.1.contains(wall);
            if faces.iter().filter(|side| is_beside(side)).count() != 1 {
                continue;
            }
            let mut is_level = true;
            for at in EDGE_VERTICES {
                let place = self.place(self.follow(edge, at)?)?;
                is_level &= (place[2] - height).abs() < SPECK_CM;
            }
            if !is_level {
                continue;
            }
            for side in &faces {
                let is_same_step = side.1.iter().any(|name| name.maker == wall.maker);
                if !is_beside(side) && !is_same_step {
                    continue;
                }
                for coedge in self.coedges(side.0)?.into_iter().flat_map(|(_, all)| all) {
                    if self.follow(coedge, COEDGE_EDGE)? == edge {
                        self.attach(coedge, &family)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The names of a face, or none
    pub fn face_names(&self, face: usize) -> Result<FaceNames> {
        for attribute in self.attributes(face)? {
            // the head of an attribute has five values, then comes its family
            if let [
                Token::Text(_, family),
                _,
                _,
                _,
                _,
                Token::Int(count),
                rest @ ..,
            ] = &values(&self.entities[attribute])[5..]
                && family == TAG.as_bytes()
            {
                let mut left = rest;
                let mut names = Vec::new();
                for _ in 0..*count {
                    let (name, rest) = FaceName::read(left)?;
                    names.push(name);
                    left = rest;
                }
                return Ok(names);
            }
        }
        Ok(Vec::new())
    }

    fn family(&self, attribute: usize) -> &[Token] {
        &values(&self.entities[attribute])[5..]
    }

    /// Takes over the number and the attributes of the body before a step, and the links of the edges
    /// between faces that the step left. The faces have their names already
    pub fn inherit(&mut self, earlier: &Self) -> Result<()> {
        let bodies = [earlier, self].map(|s| s.all("body").next().ok_or_eyre("no body"));
        let [old, new] = bodies;
        let (old, new) = (old?, new?);
        let number = values(&earlier.entities[old]).get(BODY_TAG);
        *value_mut(&mut self.entities[new], BODY_TAG)? =
            number.ok_or_eyre("a body has no number")?.clone();
        for attribute in earlier.attributes(old)? {
            // an attribute of another kind keeps its own head
            let copy = &earlier.entities[attribute];
            let head = copy.len() - values(copy).len();
            self.attach_as(new, &copy[..head], earlier.family(attribute))?;
        }
        self.link_like(earlier, |names| Ok(names.clone()))
    }

    /// Takes over the names and links of a body that a combination uses up
    pub fn absorb(&mut self, tool: &Self, combination: u64) -> Result<()> {
        let [own, other] = [&*self, tool].map(Self::body_names);
        let (own, other) = (own?, other?);
        let added = tool.family(other)[5..].to_vec();
        let [Token::Int(more), added @ ..] = added.as_slice() else {
            bail!("a body has no list of names");
        };
        let entity = &mut self.entities[own];
        match value_mut(entity, 5 + 5)? {
            Token::Int(count) => *count += more,
            other => bail!("a body has {other:?} instead of the number of its names"),
        }
        entity.extend_from_slice(added);
        self.link_like(tool, |names| {
            let names = names.iter().map(|name| name.taken_over(combination));
            names.collect()
        })
    }

    /// The attribute with the names of the body
    fn body_names(&self) -> Result<usize> {
        let body = self.all("body").next().ok_or_eyre("no body")?;
        let mut attributes = self.attributes(body)?.into_iter();
        attributes
            .find(|&attribute| self.family(attribute).first() == Some(&text(TAG)))
            .ok_or_eyre("the body has no name")
    }

    /// Links the edges like those between the same faces of another solid
    fn link_like(
        &mut self,
        other: &Self,
        now: impl Fn(&FaceNames) -> Result<FaceNames>,
    ) -> Result<()> {
        let (coedges, others) = (self.named_coedges()?, other.named_coedges()?);
        let links = {
            let (coedges, others) = (Uses::of(&coedges), Uses::of(&others));
            let mut links = Vec::new();
            for (between, coedge) in others.all {
                if others.only(between).is_none() {
                    continue;
                }
                let [own, behind] = between;
                let key = [now(own)?, now(behind)?];
                links.extend(coedges.only(&key).map(|found| (*coedge, found)));
            }
            links
        };
        for (coedge, found) in links {
            for attribute in other.attributes(coedge)? {
                let family = other.family(attribute).to_vec();
                if family.first() == Some(&text(SKETCH_LINK)) {
                    self.attach(found, &family)?;
                }
            }
        }
        Ok(())
    }

    /// Each use of an edge between two faces that have names
    fn named_coedges(&self) -> Result<Vec<NamedUse>> {
        let sides = self.sides()?;
        let mut all = Vec::new();
        for face in self.all("face") {
            let own = self.face_names(face)?;
            if own.is_empty() {
                continue;
            }
            for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
                let pair = &sides[&self.follow(coedge, COEDGE_EDGE)?];
                let other = pair.iter().find(|(id, _)| *id != face);
                if let Some((_, other)) = other
                    && !other.is_empty()
                {
                    all.push(([own.clone(), other.clone()], coedge));
                }
            }
        }
        Ok(all)
    }

    /// The edge between two places, in cm, from the first to the second
    pub fn edge_between(&self, from: [f64; 3], to: [f64; 3]) -> Result<NamedEdge> {
        let sides = self.sides()?;
        for (&edge, beside) in &sides {
            let [a, b] = EDGE_VERTICES.map(|at| self.follow(edge, at));
            let (a, b) = (a?, b?);
            let (at_a, at_b) = (self.place(a)?, self.place(b)?);
            let ends = if is_near(at_a, from) && is_near(at_b, to) {
                [a, b]
            } else if is_near(at_a, to) && is_near(at_b, from) {
                [b, a]
            } else {
                continue;
            };
            let name = |of: &Side| match of.1.as_slice() {
                [one] => Ok(one.clone()),
                names => bail!("a face beside the edge has {} names", names.len()),
            };
            let mut sides_named = [name(&beside[0])?, name(&beside[1])?];
            let normals = [beside[0].0, beside[1].0].map(|face| match self.surface(face) {
                Ok(Surface::Plane { normal, .. }) => Ok(normal),
                other => bail!("the edge lies beside {other:?}"),
            });
            let [n, m] = normals;
            let along = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            // the first side is the one before the corner, counterclockwise as seen from the end
            if dot(cross(n?, m?), along) < 0.0 {
                sides_named.swap(0, 1);
            }
            let mut end_names = Vec::new();
            for end in ends {
                // the face that meets the edge only in this end
                let mut found = BTreeSet::new();
                for (&other, pair) in &sides {
                    let [c, d] = EDGE_VERTICES.map(|at| self.follow(other, at));
                    if other != edge && (c? == end || d? == end) {
                        for of in pair {
                            found.insert(name(of)?);
                        }
                    }
                }
                found.retain(|name| !sides_named.contains(name));
                let mut found = found.into_iter();
                match (found.next(), found.next()) {
                    (Some(one), None) => end_names.push(one),
                    _ => bail!("more than three faces meet at an end of the edge"),
                }
            }
            let ends = end_names.try_into().map_err(|_| eyre::eyre!("no ends"))?;
            return Ok(NamedEdge {
                sides: sides_named,
                ends,
            });
        }
        bail!("no edge runs from {from:?} to {to:?}")
    }

    /// The two faces of each edge
    fn sides(&self) -> Result<BTreeMap<usize, [Side; 2]>> {
        let mut sides: BTreeMap<usize, Vec<Side>> = BTreeMap::new();
        for face in self.all("face") {
            let names = self.face_names(face)?;
            for (_, coedges) in self.coedges(face)? {
                for coedge in coedges {
                    sides
                        .entry(self.follow(coedge, COEDGE_EDGE)?)
                        .or_default()
                        .push((face, names.clone()));
                }
            }
        }
        let pairs = sides.into_iter().map(|(edge, faces)| {
            let count = faces.len();
            let faces = faces.try_into();
            Ok((
                edge,
                faces.map_err(|_| eyre::eyre!("an edge has {count} faces"))?,
            ))
        });
        pairs.collect()
    }

    /// How many faces and edges it has
    pub fn size(&self) -> (usize, usize) {
        (self.all("face").count(), self.all("edge").count())
    }

    /// Which entity of a later solid is the same thing as one of this solid. Faces are found by
    /// their names, and everything else by the faces around it
    fn matches(&self, later: &Self) -> Result<BTreeMap<usize, usize>> {
        let mut same = BTreeMap::from([(0, 0)]);
        for (kind, up) in [
            ("body", BODY_LUMP),
            ("lump", LUMP_SHELL),
            ("shell", SHELL_FACE),
        ] {
            // the kernel has two names for a lump
            let one = |s: &Self| match (s.all(kind).next(), s.all("region").next()) {
                (None, Some(region)) if kind == "lump" => Ok(region),
                (Some(found), _) => {
                    s.follow(found, up)?;
                    Ok(found)
                }
                _ => bail!("the solid has no {kind}"),
            };
            same.insert(one(self)?, one(later)?);
        }
        let join = |same: &mut BTreeMap<usize, usize>, a: Keys, b: &Keys| {
            for (key, old) in a.0 {
                if let (Some(old), Some(Some(new))) = (old, b.0.get(&key)) {
                    same.insert(old, *new);
                }
            }
        };
        let [a, b] = [self.keys()?, later.keys()?];
        for (a, b) in a.into_iter().zip(&b) {
            join(&mut same, a, b);
        }
        // a loop goes on when one of its edges does
        let owners = later.loops()?.into_iter();
        let owners: HashMap<usize, usize> = owners
            .flat_map(|(owner, all)| all.into_iter().map(move |coedge| (coedge, owner)))
            .collect();
        let mut taken = HashSet::new();
        for (old, coedges) in self.loops()? {
            let kept = coedges.iter().filter_map(|c| same.get(c));
            let mut owners = kept.filter_map(|coedge| owners.get(coedge).copied());
            if let Some(new) = owners.find(|new| !taken.contains(new)) {
                taken.insert(new);
                same.insert(old, new);
            }
        }
        let owners: Vec<(usize, usize)> = same.iter().map(|(&a, &b)| (a, b)).collect();
        for (old, new) in owners {
            if old == 0 {
                continue;
            }
            if is_named(&self.entities[old], "coedge")
                && let Some(old) = to(&self.entities[old], COEDGE_PCURVE)?
                && let Some(new) = to(&later.entities[new], COEDGE_PCURVE)?
            {
                same.insert(old, new);
            }
            let mut left = later.attributes(new)?;
            for attribute in self.attributes(old)? {
                let family = |s: &Self, a: usize| values(&s.entities[a])[5..].to_vec();
                let wanted = family(self, attribute);
                if let Some(at) = left.iter().position(|&a| family(later, a) == wanted) {
                    same.insert(attribute, left.remove(at));
                }
            }
        }
        Ok(same)
    }

    fn loops(&self) -> Result<Vec<(usize, Vec<usize>)>> {
        let faces: Vec<_> = self
            .all("face")
            .map(|f| self.coedges(f))
            .collect::<Result<_>>()?;
        Ok(faces.into_iter().flatten().collect())
    }

    /// What each entity is called by the names of the faces around it, kind by kind
    fn keys(&self) -> Result<Vec<Keys>> {
        let [mut faces, mut surfaces, mut edges, mut curves] = [(); 4].map(|()| Keys::default());
        let [mut coedges, mut vertices, mut points] = [(); 3].map(|()| Keys::default());
        // a face stays the same when it grows together with others, which adds names behind its own
        let named = |face: usize| {
            let mut names = self.face_names(face)?.into_iter();
            names.next().ok_or_eyre(format!("face {face} has no name"))
        };
        for face in self.all("face") {
            let key = vec![format!("{:?}", named(face)?)];
            surfaces.add(key.clone(), self.follow(face, FACE_SURFACE)?);
            faces.add(key, face);
        }
        let mut around: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        let mut uses: HashMap<usize, Vec<usize>> = HashMap::new();
        for coedge in self.all("coedge") {
            let edge = self.follow(coedge, COEDGE_EDGE)?;
            uses.entry(edge).or_default().push(coedge);
        }
        for (edge, sides) in self.sides()? {
            let mut key = Vec::new();
            for (face, _) in &sides {
                key.push(format!("{:?}", named(*face)?));
            }
            key.sort();
            for place in EDGE_VERTICES {
                around
                    .entry(self.follow(edge, place)?)
                    .or_default()
                    .extend(key.clone());
            }
            curves.add(key.clone(), self.follow(edge, EDGE_CURVE)?);
            for &coedge in uses.get(&edge).into_iter().flatten() {
                let mut own = key.clone();
                own.push(format!(
                    "{:?}",
                    values(&self.entities[coedge])[COEDGE_SENSE]
                ));
                coedges.add(own, coedge);
            }
            edges.add(key, edge);
        }
        for (vertex, faces) in around {
            let key: Vec<String> = faces.into_iter().collect();
            points.add(key.clone(), self.follow(vertex, VERTEX_POINT)?);
            vertices.add(key, vertex);
        }
        Ok(vec![
            faces, surfaces, edges, curves, coedges, vertices, points,
        ])
    }
}

/// Stores the whole balls of a stream without their seams, the way that Fusion does
pub fn open_balls(stream: &mut Stream) -> Result<()> {
    let end = stream.active();
    let mut whole = Solid {
        entities: stream.entities[..end].to_vec(),
    };
    if !whole.drop_ball_seams()? {
        return Ok(());
    }
    let kept = whole.reached(whole.all("body").collect())?;
    for entity in &mut stream.entities[end..] {
        if name(entity) == "delta_state" {
            *entity = without_gone(entity, &kept)?;
        }
    }
    stream.entities.splice(..end, whole.only(&kept)?.entities);
    Ok(())
}

/// A state of a history that adds nothing but entities which are still there. Each change is a mark,
/// the entity before it and the one after it
fn without_gone(state: &[Token], kept: &BTreeSet<usize>) -> Result<Entity> {
    let mut left = state;
    let mut own = Vec::with_capacity(state.len());
    while let Some((first, rest)) = left.split_first() {
        let [
            Token::Int(1),
            Token::Ref(before),
            Token::Ref(after),
            rest @ ..,
        ] = left
        else {
            own.push(first.clone());
            left = rest;
            continue;
        };
        ensure!(*before < 0, "a history with a whole ball changes an entity");
        let after = usize::try_from(*after)?;
        if let Some(place) = kept.iter().position(|&id| id == after) {
            own.extend([Token::Int(1), Token::Ref(-1), reference(Some(place))?]);
        }
        left = rest;
    }
    Ok(own)
}

/// Whether a whole ball of the solids has a seam. Fails when a face without a loop is no ball
pub fn has_ball_seam(stream: &Stream) -> Result<bool> {
    let whole = Solid {
        entities: stream.entities[..stream.active()].to_vec(),
    };
    Ok(!whole.seamed_balls()?.is_empty())
}

/// The bodies after a step as one list of entities: the head, all bodies, and the parts of each
struct Joined {
    entities: Vec<Entity>,
    /// Where the entities of each body went
    places: Vec<Vec<usize>>,
}

impl Joined {
    fn of(bodies: &[Solid]) -> Result<Self> {
        let first = bodies.first().ok_or_eyre("no body is left")?;
        let mut entities = vec![first.entities[0].clone()];
        let mut places = Vec::with_capacity(bodies.len());
        let mut next = 1 + bodies.len();
        for (number, body) in bodies.iter().enumerate() {
            let own = body.all("body").next().ok_or_eyre("no body")?;
            let place = (0..body.entities.len()).map(|id| match id {
                0 => 0,
                id if id == own => 1 + number,
                _ => {
                    next += 1;
                    next - 1
                }
            });
            places.push(place.collect::<Vec<_>>());
        }
        entities.resize(next, Vec::new());
        for (body, places) in bodies.iter().zip(&places) {
            for (entity, &place) in body.entities.iter().zip(places).skip(1) {
                let to = |old: usize| places.get(old).copied().ok_or_eyre("a loose reference");
                entities[place] = moved(entity, to)?;
            }
        }
        Ok(Self { entities, places })
    }

    /// Which entity after a later step is the same thing as one of this step. Bodies never change
    /// their order, and new ones come after the others
    fn matches(
        &self,
        later: &Self,
        now: &[Solid],
        next: &[Solid],
    ) -> Result<BTreeMap<usize, usize>> {
        ensure!(now.len() <= next.len(), "a step took a body away");
        let mut same = BTreeMap::new();
        for (number, (old, new)) in now.iter().zip(next).enumerate() {
            let (from, to) = (&self.places[number], &later.places[number]);
            same.extend(old.matches(new)?.into_iter().map(|(a, b)| (from[a], to[b])));
        }
        Ok(same)
    }
}

/// Entities by the names around them. A key that two of them share finds neither
#[derive(Default)]
struct Keys(BTreeMap<Vec<String>, Option<usize>>);

impl Keys {
    fn add(&mut self, key: Vec<String>, entity: usize) {
        self.0
            .entry(key)
            .and_modify(|found| *found = None)
            .or_insert(Some(entity));
    }
}

/// An entity through all steps
struct Slot {
    /// Its values after each step that changed it, with references to slots
    revisions: Vec<(usize, Entity)>,
    /// The step that took it away
    removed: Option<usize>,
}

/// Makes the stream of a timeline from the bodies after each step
/// The state of the first step is one above [`FIRST_STATE`], and each later one follows
pub fn history(head: &Head, states: &[Vec<Solid>]) -> Result<Stream> {
    let solids = states.iter().map(|bodies| Joined::of(bodies));
    let solids = solids.collect::<Result<Vec<_>>>()?;
    let last = solids.last().ok_or_eyre("a history needs a step")?;
    let mut slots: Vec<Slot> = Vec::new();
    // the slot of each entity of the solid before
    let mut before: Vec<usize> = Vec::new();
    for (step, solid) in solids.iter().enumerate() {
        let kept: BTreeMap<usize, usize> = match step.checked_sub(1) {
            Some(earlier) => {
                let same = solids[earlier].matches(solid, &states[earlier], &states[step])?;
                let count = same.len();
                let turned: BTreeMap<_, _> =
                    same.into_iter().map(|(old, new)| (new, old)).collect();
                ensure!(turned.len() == count, "two things became one");
                turned
            }
            None => BTreeMap::new(),
        };
        let mut now = Vec::with_capacity(solid.entities.len());
        for place in 0..solid.entities.len() {
            now.push(if let Some(old) = kept.get(&place) {
                before[*old]
            } else {
                slots.push(Slot {
                    revisions: Vec::new(),
                    removed: None,
                });
                slots.len() - 1
            });
        }
        for (entity, &slot) in solid.entities.iter().zip(&now) {
            let own = moved(entity, |place| {
                Ok(*now.get(place).ok_or_eyre("a loose reference")?)
            })?;
            let revisions = &mut slots[slot].revisions;
            if revisions.last().is_none_or(|(_, old)| *old != own) {
                revisions.push((step, own));
            }
        }
        let alive: BTreeSet<_> = now.iter().copied().collect();
        for gone in before.iter().filter(|slot| !alive.contains(slot)) {
            slots[*gone].removed = Some(step);
        }
        before = now;
    }

    // the last solid comes first, and every older revision has a number after it
    let mut numbers: BTreeMap<usize, usize> = before
        .iter()
        .enumerate()
        .map(|(place, &slot)| (slot, place))
        .collect();
    let mut next = last.entities.len();
    let mut old = Vec::new();
    let mut changes = vec![Vec::new(); solids.len()];
    for step in (0..solids.len()).rev() {
        for (id, slot) in slots.iter().enumerate() {
            let newest = slot.revisions.iter().rposition(|(from, _)| *from < step);
            let is_changed = slot.revisions.iter().any(|(from, _)| *from == step);
            let rows = &mut changes[step];
            let mut archive = |numbers: &mut BTreeMap<usize, usize>| -> Result<usize> {
                let revision = newest.ok_or_eyre("a step changes what is not there")?;
                old.push(slot.revisions[revision].1.clone());
                next += 1;
                numbers.entry(id).or_insert(next - 1);
                Ok(next - 1)
            };
            if slot.removed == Some(step) {
                let number = archive(&mut numbers)?;
                rows.push([Some(number), None]);
            } else if is_changed && newest.is_some() {
                let number = archive(&mut numbers)?;
                rows.push([Some(number), Some(id)]);
            } else if is_changed && id != 0 {
                rows.push([None, Some(id)]);
            }
        }
    }

    let number = |slot: usize| {
        numbers
            .get(&slot)
            .copied()
            .ok_or_eyre("a slot has no number")
    };
    let mut entities = Vec::with_capacity(next + solids.len() + 4);
    for &slot in &before {
        let (_, newest) = slots[slot].revisions.last().ok_or_eyre("a slot is empty")?;
        entities.push(moved(newest, number)?);
    }
    let states = solids.len();
    let revisions = slots.iter().flat_map(|slot| &slot.revisions);
    let free = NextFreeTag::above(revisions.map(|(_, entity)| entity))?;
    entities.push(preamble(states, free)?);
    // the last state comes first, then the one before all steps, then the others
    let order = std::iter::once(states)
        .chain(std::iter::once(0))
        .chain((1..states).rev());
    let node = |state: usize| -> Result<i64> {
        let place = if state == states {
            0
        } else if state == 0 {
            1
        } else {
            1 + states - state
        };
        Ok(place.try_into()?)
    };
    for state in order {
        let around = [
            (state < states).then(|| node(state + 1)),
            (state > 0).then(|| node(state - 1)),
        ];
        let [later, earlier] = around.map(|n| n.unwrap_or(Ok(-1)));
        let mut entity = vec![
            Token::Name("delta_state".to_owned()),
            Token::Int(FIRST_STATE + i64::try_from(state)?),
            Token::Int(1),
            Token::Int(0),
            Token::Ref(later?),
            Token::Ref(earlier?),
            Token::Ref(node(state)?),
            Token::Ref(-1),
            Token::Ref(0),
            Token::Is(false),
        ];
        if let Some(step) = state.checked_sub(1) {
            entity.extend([Token::Int(1), Token::Ref(node(state)?), Token::Int(2)]);
            for [from, slot] in &changes[step] {
                let slot = slot.map(number).transpose()?;
                entity.extend([Token::Int(1), reference(*from)?, reference(slot)?]);
            }
            entity.push(Token::Int(0));
        }
        entity.extend([Token::Int(0), Token::Int(0)]);
        entities.push(entity);
    }
    let mut section = ending(["End", "of", "ASM", "History"], "Section");
    for entity in old {
        // what comes first follows the mark without an end between them
        let mut whole = std::mem::take(&mut section);
        whole.extend(moved(&entity, number)?);
        entities.push(whole);
    }
    section.extend(ending(["End", "of", "ASM"], "data"));
    entities.push(section);
    let head = Head {
        flags: head.flags | 1,
        ..checked(head, &entities)?
    };
    Ok(Stream { head, entities })
}

/// Sets the values of the head that follow from the entities or are the same in all files
pub fn checked(head: &Head, entities: &[Entity]) -> Result<Head> {
    let bodies = entities
        .iter()
        .skip(1)
        .take_while(|e| is_named(e, "body"))
        .count();
    let mut head = head.clone();
    head.first_owned = (1 + bodies).try_into()?;
    [head.scales[1], head.scales[2]] = TOLERANCES;
    Ok(head)
}

fn ending<const N: usize>(first: [&str; N], last: &str) -> Entity {
    let first = first.into_iter().map(|part| Token::Base(part.to_owned()));
    first
        .chain(std::iter::once(Token::Name(last.to_owned())))
        .collect()
}

fn preamble(states: usize, free: NextFreeTag) -> Result<Entity> {
    let newest = FIRST_STATE + i64::try_from(states)?;
    let mut entity = ending(["Begin", "of", "ASM", "History"], "Data");
    entity.extend([
        Token::Name("history_stream".to_owned()),
        Token::Int(newest),
        Token::Int(newest),
        Token::Int(0),
        free.token(),
        Token::Ref(-1),
        Token::Ref(0),
        Token::Ref(1),
        Token::Ref(-1),
    ]);
    Ok(entity)
}

/// Whether a value is a reference to the place `end` or one after it
fn names_beyond(value: &Token, end: usize) -> bool {
    matches!(value, Token::Ref(id) if usize::try_from(*id).is_ok_and(|id| id >= end))
}

fn moved(entity: &[Token], place: impl Fn(usize) -> Result<usize>) -> Result<Entity> {
    let values = entity.iter().map(|value| match value {
        Token::Ref(id) if *id >= 0 => reference(Some(place(usize::try_from(*id)?)?)),
        other => Ok(other.clone()),
    });
    values.collect()
}
