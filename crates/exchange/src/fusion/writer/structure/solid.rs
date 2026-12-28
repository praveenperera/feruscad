//! The solid after each step of a timeline, and the stream that holds all of them
//!
//! Such a stream stores the last solid in full, and for each step what it added, changed and took
//! away. Faces have names that say which step made them and from what. The names stay the same when
//! a size changes, so everything that hangs on a face can be found again by them

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::kernel::{Entity, Head, Stream, TextWidth, Token, name};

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
    pub token: String,
    /// The lasting number of the step
    pub step: i64,
}

impl FaceName {
    /// A part of a step
    pub fn new(token: impl ToString, step: u64) -> Result<Self> {
        Ok(Self {
            token: token.to_string(),
            step: step.try_into()?,
        })
    }
}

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
    /// Anything else, by the name of its kind
    Other(String),
}

impl Surface {
    /// Whether two faces lie on one surface with their material on the same side
    fn is_same(&self, other: &Self) -> bool {
        let less = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        match (self, other) {
            (Self::Plane { at, normal }, Self::Plane { at: b, normal: m }) => {
                is_near(*normal, *m) && dot(less(*b, *at), *normal).abs() < SPECK
            }
            (
                Self::Cylinder {
                    at,
                    axis,
                    radius,
                    is_hollow,
                },
                Self::Cylinder {
                    at: b,
                    axis: other,
                    radius: r,
                    is_hollow: h,
                },
            ) => {
                let turned = cross(*axis, *other);
                let off = cross(less(*b, *at), *axis);
                is_near(turned, [0.0; 3])
                    && is_near(off, [0.0; 3])
                    && (radius - r).abs() < SPECK
                    && is_hollow == h
            }
            _ => false,
        }
    }
}

/// What counts as nothing, in cm
const SPECK: f64 = 1e-7;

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
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < SPECK)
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

/// The values of an entity after its name
fn values(entity: &[Token]) -> &[Token] {
    let names = entity
        .iter()
        .take_while(|t| matches!(t, Token::Name(_) | Token::Base(_)));
    &entity[names.count()..]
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
const COEDGE_EDGE: usize = 6;
const COEDGE_SENSE: usize = 7;
const EDGE_VERTICES: [usize; 2] = [3, 5];
const EDGE_CURVE: usize = 8;
const VERTEX_POINT: usize = 5;

/// A face beside an edge with its name
type Side = (usize, Option<FaceName>);

impl Solid {
    /// The bodies that are there after the last step of a stream, with the names that they have
    pub fn named(stream: &Stream) -> Result<Vec<Self>> {
        let whole = Self {
            entities: stream.entities[..stream.active()].to_vec(),
        };
        let bodies: Vec<_> = whole.all("body").collect();
        ensure!(!bodies.is_empty(), "the stream has no body");
        bodies.into_iter().map(|body| whole.part(body)).collect()
    }

    /// The only body of a stream, without the names and links that it has
    pub fn bare(stream: &Stream) -> Result<Self> {
        match Self::named(stream)?.as_slice() {
            [one] => one.without_names(),
            all => bail!("one body is expected, and {} are there", all.len()),
        }
    }

    /// Everything that a body leads to, behind the head of the kernel
    fn part(&self, body: usize) -> Result<Self> {
        let mut found = BTreeSet::from([0]);
        let mut left = vec![body];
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
        let place = |old: usize| {
            let new = found.iter().position(|&id| id == old);
            new.ok_or_eyre("a loose reference")
        };
        let entities = found.iter().map(|&id| moved(&self.entities[id], place));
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

    /// The uses of edges around a face, loop by loop
    fn coedges(&self, face: usize) -> Result<Vec<(usize, Vec<usize>)>> {
        let mut loops = Vec::new();
        for ring in self.chain(self.follow(face, FACE_LOOP)?)? {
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

    /// The corners of each loop around a face, as numbers that are the same for the same places
    fn outline(&self, face: usize) -> Result<BTreeSet<BTreeSet<[i64; 3]>>> {
        let mut rings = BTreeSet::new();
        for (_, coedges) in self.coedges(face)? {
            let mut ring = BTreeSet::new();
            for coedge in coedges {
                let edge = self.follow(coedge, COEDGE_EDGE)?;
                for at in EDGE_VERTICES {
                    let place = self.place(self.follow(edge, at)?)?;
                    ring.insert(place.map(|x| (x / SPECK / 10.0).round() as i64));
                }
            }
            rings.insert(ring);
        }
        Ok(rings)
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
    pub fn name_face(&mut self, face: usize, of: &FaceName) -> Result<()> {
        ensure!(
            self.face_name(face)?.is_none(),
            "face {face} has a name already"
        );
        let family = [
            text(TAG),
            Token::Int(3),
            Token::Int(3),
            Token::Int(-1),
            text(&format!("{TAG} ")),
            Token::Int(1),
            Token::Int(of.token.len().try_into()?),
            text(&of.token),
            Token::Int(0),
            Token::Int(1),
            Token::Int(of.step),
            Token::Int(0),
        ];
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
    pub fn plain(bodies: &[Self], head: &Head) -> Result<Stream> {
        let bare = bodies.iter().map(Self::without_names);
        let mut entities = Joined::of(&bare.collect::<Result<Vec<_>>>()?)?.entities;
        entities.push(ending(["End", "of", "ASM"], "data"));
        let head = Head {
            flags: head.flags & !1,
            ..checked(head, &entities)?
        };
        Ok(Stream { head, entities })
    }

    /// Links the edges between two faces to the curve of a sketch that both came from. The first face
    /// is the wall, and the other one only gets a link when the same step made it, as the references
    /// have it
    pub fn link_edges(&mut self, between: [&FaceName; 2], curve: u64, is_hole: bool) -> Result<()> {
        let sense = if is_hole { u32::MAX } else { 0 };
        let link = format!("{curve} 0 {sense} 0 1 1");
        let family = [
            text(SKETCH_LINK),
            Token::Int(1),
            Token::Int(1),
            Token::Int(3),
            text(&link),
        ];
        let sides = self.sides()?;
        let mut is_linked = false;
        for (edge, faces) in sides {
            let names = [faces[0].1.as_ref(), faces[1].1.as_ref()];
            let wanted = between.map(Some);
            if names != wanted && names != [wanted[1], wanted[0]] {
                continue;
            }
            for (face, name) in faces {
                if name.as_ref() != wanted[0] && between[0].step != between[1].step {
                    continue;
                }
                for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
                    if self.follow(coedge, COEDGE_EDGE)? == edge {
                        self.attach(coedge, &family)?;
                        is_linked = true;
                    }
                }
            }
        }
        ensure!(is_linked, "no edge lies between {between:?}");
        Ok(())
    }

    /// The name of a face
    pub fn face_name(&self, face: usize) -> Result<Option<FaceName>> {
        for attribute in self.attributes(face)? {
            // the head of an attribute has five values, then comes its family
            if let [
                Token::Text(_, family),
                _,
                _,
                _,
                _,
                Token::Int(_),
                Token::Int(_),
                rest @ ..,
            ] = &values(&self.entities[attribute])[5..]
                && family == TAG.as_bytes()
                && let [
                    Token::Text(_, token),
                    _,
                    Token::Int(1),
                    Token::Int(step),
                    ..,
                ] = rest
            {
                let token = String::from_utf8(token.clone())?;
                return Ok(Some(FaceName { token, step: *step }));
            }
        }
        Ok(None)
    }

    /// Takes over the names of the body, of the faces that lie on the same surfaces, and the links
    /// of the edges between them. Gives the faces that are left
    pub fn inherit(&mut self, earlier: &Self) -> Result<Vec<usize>> {
        let family = |s: &Self, a: usize| values(&s.entities[a])[5..].to_vec();
        let mut known = Vec::new();
        for (face, surface) in earlier.faces()? {
            let name = earlier.face_name(face)?.ok_or_eyre("a face has no name")?;
            known.push((surface, earlier.outline(face)?, name));
        }
        let mut left = Vec::new();
        let mut taken = BTreeSet::new();
        let current = self.faces()?;
        for (face, surface) in &current {
            let face = *face;
            let mut same = known.iter().filter(|(old, ..)| old.is_same(surface));
            let name = match (same.next(), same.next()) {
                (None, _) => None,
                (Some((.., name)), None)
                    if !current
                        .iter()
                        .any(|(id, other)| *id != face && other.is_same(surface)) =>
                {
                    Some(name)
                }
                // several faces lie on one surface, and the right one has the same loop of corners
                _ => {
                    let own = self.outline(face)?;
                    let mut same = known.iter().filter(|(old, outline, _)| {
                        old.is_same(surface) && outline.iter().any(|ring| own.contains(ring))
                    });
                    let name = same.next().map(|(.., name)| name);
                    ensure!(same.next().is_none(), "two faces share a loop");
                    name
                }
            };
            match name {
                Some(name) => {
                    ensure!(taken.insert(name), "two faces are {name:?} now");
                    self.name_face(face, name)?;
                }
                None => left.push(face),
            }
        }

        let bodies = [earlier, self].map(|s| s.all("body").next().ok_or_eyre("no body"));
        let [old, new] = bodies;
        let (old, new) = (old?, new?);
        for attribute in earlier.attributes(old)? {
            // an attribute of another kind keeps its own head
            let copy = &earlier.entities[attribute];
            let head = copy.len() - values(copy).len();
            self.attach_as(new, &copy[..head], &family(earlier, attribute))?;
        }

        let mut links = Vec::new();
        for (key, coedge) in earlier.named_coedges()? {
            for attribute in earlier.attributes(coedge)? {
                let family = family(earlier, attribute);
                if family.first() == Some(&text(SKETCH_LINK)) {
                    links.push((key.clone(), family));
                }
            }
        }
        let coedges = self.named_coedges()?;
        for (key, family) in links {
            if let Some((_, coedge)) = coedges.iter().find(|(other, _)| *other == key) {
                self.attach(*coedge, &family)?;
            }
        }
        Ok(left)
    }

    /// Each use of an edge by a face, with the names of that face and the one behind the edge. Uses
    /// that share both names are left out, and so are those by a face without a name
    fn named_coedges(&self) -> Result<Vec<([FaceName; 2], usize)>> {
        let sides = self.sides()?;
        let mut all: Vec<([FaceName; 2], usize)> = Vec::new();
        for face in self.all("face") {
            let Some(own) = self.face_name(face)? else {
                continue;
            };
            for coedge in self.coedges(face)?.into_iter().flat_map(|(_, all)| all) {
                let pair = &sides[&self.follow(coedge, COEDGE_EDGE)?];
                let other = pair.iter().find(|(id, _)| *id != face);
                if let Some((_, Some(other))) = other {
                    all.push(([own.clone(), other.clone()], coedge));
                }
            }
        }
        let count = |key: &[FaceName; 2]| all.iter().filter(|(k, _)| k == key).count();
        Ok(all
            .iter()
            .filter(|(key, _)| count(key) == 1)
            .cloned()
            .collect())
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
            let name =
                |of: &(usize, Option<FaceName>)| of.1.clone().ok_or_eyre("a face has no name");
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
            for (_, coedges) in self.coedges(face)? {
                for coedge in coedges {
                    let side = (face, self.face_name(face)?);
                    sides
                        .entry(self.follow(coedge, COEDGE_EDGE)?)
                        .or_default()
                        .push(side);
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
        for (old, coedges) in self.loops()? {
            let kept = coedges.iter().filter_map(|c| same.get(c));
            for &coedge in kept.collect::<Vec<_>>() {
                let owner = later
                    .loops()?
                    .into_iter()
                    .find(|(_, all)| all.contains(&coedge));
                if let Some((new, _)) = owner
                    && !same.values().any(|&taken| taken == new)
                {
                    same.insert(old, new);
                    break;
                }
            }
        }
        let owners: Vec<(usize, usize)> = same.iter().map(|(&a, &b)| (a, b)).collect();
        for (old, new) in owners {
            if old == 0 {
                continue;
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
        let named = |face: usize| {
            self.face_name(face)?
                .ok_or_eyre(format!("face {face} has no name"))
        };
        for face in self.all("face") {
            let key = vec![format!("{:?}", named(face)?)];
            surfaces.add(key.clone(), self.follow(face, FACE_SURFACE)?);
            faces.add(key, face);
        }
        let mut around: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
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
            for coedge in self.all("coedge") {
                if self.follow(coedge, COEDGE_EDGE)? == edge {
                    let mut own = key.clone();
                    own.push(format!(
                        "{:?}",
                        values(&self.entities[coedge])[COEDGE_SENSE]
                    ));
                    coedges.add(own, coedge);
                }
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
        for (number, (body, places)) in bodies.iter().zip(&places).enumerate() {
            for (entity, &place) in body.entities.iter().zip(places).skip(1) {
                let to = |old: usize| places.get(old).copied().ok_or_eyre("a loose reference");
                entities[place] = moved(entity, to)?;
            }
            // each body states its place in the list
            *value_mut(&mut entities[1 + number], 1)? = Token::Int(number.try_into()?);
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
    entities.push(preamble(states)?);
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
    if old.is_empty() {
        entities.push(std::mem::take(&mut section));
    }
    for entity in old {
        // the first of them follows the mark without an end between them
        let mut whole = std::mem::take(&mut section);
        whole.extend(moved(&entity, number)?);
        entities.push(whole);
    }
    entities.push(ending(["End", "of", "ASM"], "data"));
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

fn preamble(states: usize) -> Result<Entity> {
    let newest = FIRST_STATE + i64::try_from(states)?;
    let mut entity = ending(["Begin", "of", "ASM", "History"], "Data");
    entity.extend([
        Token::Name("history_stream".to_owned()),
        Token::Int(newest),
        Token::Int(newest),
        Token::Int(0),
        // what this counts is not known. Files with one or two steps mostly have 1 here
        Token::Int(1),
        Token::Ref(-1),
        Token::Ref(0),
        Token::Ref(1),
        Token::Ref(-1),
    ]);
    Ok(entity)
}

fn moved(entity: &[Token], place: impl Fn(usize) -> Result<usize>) -> Result<Entity> {
    let values = entity.iter().map(|value| match value {
        Token::Ref(id) if *id >= 0 => reference(Some(place(usize::try_from(*id)?)?)),
        other => Ok(other.clone()),
    });
    values.collect()
}
