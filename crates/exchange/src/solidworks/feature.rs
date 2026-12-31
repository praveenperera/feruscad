// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to resolve SOLIDWORKS mate face names against generated part features.
// Upstream codec: cadmpeg-codec-sldprt by the cadmpeg contributors.

//! Writes the boss, cuts, patterns, fillets and chamfers, and the names of the faces and edges that they use

use eyre::{Result, ensure};

use super::archive::{Archive, Object, Value};
use super::graph::{self, Axis, Reach, SizeId};
use super::ir::{Curve, CurveId, Millimetres, Sketch};
use super::solid::End;

/// The schema that determines the object layout
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// The format number: 14000 is SOLIDWORKS 2021
    pub number: u32,
    /// The revision of this synthetic part
    pub revision: u32,
}

/// The selected schema and synthetic revision
pub const VERSION: Version = Version {
    number: 14000,
    revision: 1,
};

/// A time in whole seconds since 1970
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp(u32);

impl Stamp {
    /// Seconds since 1970
    pub fn new(unix: u32) -> Self {
        Self(unix)
    }

    /// Seconds since 1970
    pub fn unix(self) -> u32 {
        self.0
    }

    /// The Windows file time
    pub fn ticks(self) -> u64 {
        u64::from(self.0) * 10_000_000 + 116_444_736_000_000_000
    }

    /// The Windows file time, high word first as in a feature
    fn file_time(self) -> [u32; 2] {
        let ticks = self.ticks();
        [(ticks >> 32) as u32, ticks as u32]
    }
}

/// Gives out the ids of dimensions
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ids {
    next: u32,
}

impl Ids {
    /// Starts with the id `next`
    pub fn new(next: u32) -> Self {
        Self { next }
    }

    /// Takes the next id
    pub fn take(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    /// The id that is free
    pub fn free(self) -> u32 {
        self.next
    }
}

/// The fields that each feature starts with
#[derive(Debug, Clone, Copy)]
pub struct Head<'a> {
    /// The name in the tree
    pub name: &'a str,
    /// Operation family, Boolean form and schema
    pub family: u32,
    /// Its id
    pub id: u32,
    /// The sketches it uses
    pub parents: &'a [Object],
    /// When it was made
    pub stamp: Stamp,
}

impl Head<'_> {
    /// A sketch or another feature without an operation
    pub const SKETCH: u32 = 0x4000_0000;
    const BOSS: u32 = 0x4000_0140;
    const CUT: u32 = 0x4002_01ca;
}

/// Writes the fields that each feature starts with
pub fn head(archive: &mut Archive, head: &Head<'_>) {
    head_over(archive, head, head.parents.len() as u16, |archive| {
        for parent in head.parents {
            archive.refer(*parent);
        }
    });
}

/// The same fields for a folder, which holds its members where a feature refers to its parents
pub fn head_over(
    archive: &mut Archive,
    head: &Head<'_>,
    members: u16,
    write: impl FnOnce(&mut Archive),
) {
    archive.named(head.name, head.family, head.id, 0);
    archive.zeros(6);
    archive.u16(members);
    write(archive);
    archive.zeros(12);
    archive.u32(VERSION.revision);
    archive.zeros(5);
    const DATE: u32 = 2_025_001;
    archive.words(&[VERSION.number, DATE, VERSION.number, 0, 0, DATE]);
    archive.u16(0);
    archive.text("");
    archive.byte(0);
    archive.u16(u16::MAX);
    archive.u16(0);
    archive.byte(3);
    archive.unset(8);
    archive.u32((-1f32).to_bits());
    archive.words(&[0, 0, 0, 4 << 16, 0, 0, u32::MAX]);
    for word in head.stamp.file_time() {
        archive.u32(word);
    }
    archive.u16(2);
    archive.words(&[320_108, 1, 0]);
}

/// A feature by its id and its time, which together name the faces it makes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Maker {
    /// The id of the feature
    pub id: u32,
    /// When it was made
    pub stamp: Stamp,
}

/// A face, named by the feature and the curve that make it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// The end of a boss: on the sketch plane, or across from it
    End(Maker, End),
    /// The side of a boss over one curve
    Side(Maker, CurveId),
    /// The side of a cut over one curve
    CutSide(Maker, CurveId),
    /// The floor of a blind cut
    CutFloor(Maker),
    /// The face over the edge with this place in a fillet or a chamfer
    Blend(Maker, usize),
    /// A face of a pattern, by its steps from the original in both directions and the face there
    Copied(Maker, [u32; 2], Seed),
}

/// A face that a pattern copies
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seed {
    /// The side of a cut over one curve
    Side(Maker, CurveId),
    /// The floor of a blind cut
    Floor(Maker),
}

impl From<Seed> for Face {
    fn from(seed: Seed) -> Self {
        match seed {
            Seed::Side(maker, curve) => Self::CutSide(maker, curve),
            Seed::Floor(maker) => Self::CutFloor(maker),
        }
    }
}

impl Face {
    pub(super) fn maker(self) -> Maker {
        match self {
            Self::End(maker, _)
            | Self::Side(maker, _)
            | Self::CutSide(maker, _)
            | Self::CutFloor(maker)
            | Self::Blend(maker, _)
            | Self::Copied(maker, ..) => maker,
        }
    }

    /// The classes of names in the tree with their numbers in the solid
    const CLASSES: [(&'static str, u32); 6] = [
        ("moEndFaceSurfIdRep_c", 40),
        ("moFromSktEntSurfIdRep_c", 74),
        ("moFromSktEnt3IntSurfIdRep_c", 83),
        ("moEndFace3IntSurfIdRep_c", 81),
        ("moFilletSurfIdRep_c", 72),
        ("moLPatternSurfIdRep_c", 57),
    ];

    /// The number in the solid for a class of the tree
    pub(super) fn number(class: &str) -> Option<u32> {
        let mut classes = Self::CLASSES.iter();
        classes
            .find(|(name, _)| *name == class)
            .map(|(_, number)| *number)
    }

    fn class(self) -> (&'static str, u32) {
        Self::CLASSES[match self {
            Self::End(..) => 0,
            Self::Side(..) => 1,
            Self::CutSide(..) => 2,
            Self::CutFloor(_) => 3,
            Self::Blend(..) => 4,
            Self::Copied(..) => 5,
        }]
    }

    /// The numbers that tell it from the other faces of its feature
    pub(super) fn own(self) -> Vec<u32> {
        match self {
            Self::End(_, end) => vec![u32::from(end == End::Far), 0],
            Self::Side(_, curve) => vec![curve.0 as u32 + 1],
            Self::CutSide(_, curve) => vec![curve.0 as u32 + 1, u32::MAX, 0],
            Self::CutFloor(_) => vec![1, 0, 0],
            Self::Blend(_, place) => vec![place as u32 + 1],
            Self::Copied(_, steps, seed) => {
                let mut own = steps.to_vec();
                own.extend(Self::from(seed).integers());
                own
            }
        }
    }

    /// The name as text, which a mate uses
    pub(super) fn text(self) -> String {
        let own = self.own().into_iter();
        // an unset number stands as -1
        let own = own.map(|number| format!("{},", number as i32));
        let own: String = own.collect();
        format!("{},{},{own}", self.class().0, self.maker().id)
    }

    /// The integers that name it in the solid, where the tree finds it again
    pub fn integers(self) -> Vec<u32> {
        let Maker { id, stamp } = self.maker();
        let mut integers = vec![self.class().1, id, stamp.unix(), 0];
        integers.extend(self.own());
        integers
    }
}

/// The document that a name belongs to. The first name holds it, and the others refer to it
#[derive(Debug, Clone)]
pub struct Names {
    document: String,
    stamp: Stamp,
    object: Option<Object>,
}

impl Names {
    /// Attach the sketch plane to the end face so it follows edits of the stock thickness
    pub fn upper(&mut self, archive: &mut Archive, base: Maker) {
        let ring = [3, 0, 1, 2].map(|i| Face::Side(base, CurveId(i)));
        self.face_ref(archive, FaceUse::Face, Face::End(base, End::Far), &[&ring]);
    }
    /// Names for the faces of the part `document`
    pub fn new(document: &str, stamp: Stamp) -> Self {
        Self {
            document: document.to_owned(),
            stamp,
            object: None,
        }
    }

    fn maker(&mut self, archive: &mut Archive, maker: Maker) {
        archive.open("moFR_c");
        if let Some(object) = self.object {
            archive.refer(object);
        } else {
            self.object = Some(archive.open("moExtObject_c"));
            archive.open("moCStringHandle_c");
            archive.text("");
            archive.open("moCStringHandle_c");
            archive.text(&self.document);
            archive.u16(2);
            archive.byte(0);
            archive.u32(self.stamp.unix());
            for _ in 0..3 {
                archive.text("");
            }
            archive.zeros(18);
            archive.text("Default");
            archive.zeros(12);
        }
        archive.u32(maker.id);
        archive.u32(maker.stamp.unix());
    }

    fn face(&mut self, archive: &mut Archive, face: Face) {
        archive.open(face.class().0);
        archive.zeros(2);
        self.maker(archive, face.maker());
        archive.words(&face.own());
    }

    /// Names a face by itself and the faces along each of its loops
    ///
    /// A side has one loop. The wall of a through hole has two, one at each end
    fn face_ref(&mut self, archive: &mut Archive, purpose: FaceUse, face: Face, loops: &[&[Face]]) {
        archive.open("moFaceRef_c");
        let neighbours: usize = loops.iter().map(|faces| faces.len()).sum();
        let selector = match purpose {
            FaceUse::Body => 0,
            FaceUse::Face => 3,
        };
        selection(archive, (1 + neighbours + loops.len()) as u32, selector);
        self.face(archive, face);
        for (place, faces) in loops.iter().enumerate() {
            if place > 0 {
                archive.u16(0);
            }
            faces.iter().for_each(|face| self.face(archive, *face));
        }
        archive.zeros(10);
        archive.u32(VERSION.number);
        archive.zeros(8);
    }

    /// Names an edge by its two faces and then the faces at its ends
    fn edge_ref(&mut self, archive: &mut Archive, faces: [Face; 4]) -> Object {
        let object = archive.open("moEdgeRef_c");
        selection(archive, 4, 2);
        faces.iter().for_each(|face| self.face(archive, *face));
        archive.zeros(8);
        archive.u32(VERSION.number);
        archive.zeros(4);
        object
    }

    fn wall(&mut self, archive: &mut Archive, purpose: FaceUse, wall: Wall) {
        self.face_ref(archive, purpose, wall.face, &[&wall.around]);
    }

    /// Writes the edge that a direction of a pattern runs along, and then the line of it from the origin
    fn edge_line(
        &mut self,
        archive: &mut Archive,
        course: &Course,
        (boss, sides): (Maker, usize),
        body: Step,
    ) {
        let side = |curve| Face::Side(boss, CurveId(curve));
        let last = side(sides - 1);
        let start = Face::End(boss, End::Start);
        // the first side of the outline lies on the x axis and the last one on the y axis
        let (faces, along) = match course.axis {
            Axis::X => ([side(0), start, last, side(1)], [1.0, 0.0]),
            Axis::Y => ([last, start, side(sides - 2), side(0)], [0.0, 1.0]),
        };
        archive.open("moLineRef_w");
        component(archive, "moCompEdge_c", Some((body.body, body.body)));
        self.edge_ref(archive, faces);
        archive.words(&[1, 0, body.body]);
        archive.zeros(12);
        archive.words(&[(-12_345i32) as u32; 3]);
        archive.words(&[0, VERSION.number]);
        archive.zeros(20);
        archive.f64s([course.length.metres()]);
        archive.f64s([0.0; 3]);
        archive.f64s([along[0], along[1], 0.0]);
        archive.byte(0);
    }
}

/// What a face name stands for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaceUse {
    /// The face itself
    Face,
    /// The whole body that the face is on
    Body,
}

/// A body after one step of the tree. `Config-0` holds these objects
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// The object in `Config-0`
    pub object: Object,
    /// The id of the body
    pub body: u32,
    /// The mark in the history of the kernel after this step
    pub mark: u32,
}

/// What a box is around, because the record of a boss has one word more
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Boxed {
    /// The material that a boss adds
    Added,
    /// The material that a cut takes away
    Removed,
}

fn box_around(archive: &mut Archive, owner: Object, from: [f64; 3], to: [f64; 3], boxed: Boxed) {
    archive.open("moBBoxCenterData_c");
    archive.u32(1);
    let centre = [0, 1, 2].map(|axis| (from[axis] + to[axis]) / 2.0);
    let reach = [0, 1, 2].map(|axis| to[axis] - from[axis]);
    archive.f64s(centre);
    archive.f64s([reach.iter().map(|side| side * side).sum::<f64>().sqrt()]);
    archive.zeros(8);
    if boxed == Boxed::Added {
        archive.u32(1);
    }
    archive.zeros(6);
    archive.refer(owner);
    archive.u16(1);
    archive.u32(1);
    archive.refer(owner);
    archive.words(&[0, 0, 1, 0, 1]);
}

/// A feature of the tree by its name, its id and its time
#[derive(Debug, Clone, Copy)]
pub struct Owner<'a> {
    /// The name
    pub name: &'a str,
    /// The id and the time
    pub maker: Maker,
}

/// A sketch and its object in the tree
#[derive(Debug, Clone, Copy)]
pub struct Profile<'a> {
    /// The sketch
    pub sketch: &'a Sketch,
    /// The object
    pub drawn: Object,
}

/// The size of a feature, and the id of its dimension
#[derive(Debug, Clone, Copy)]
pub struct Driven {
    /// The size
    pub size: Millimetres,
    /// The id
    pub id: u32,
}

/// Writes the boss over `profile`
pub fn boss(
    archive: &mut Archive,
    names: &mut Names,
    profile: Profile<'_>,
    depth: Driven,
    owner: &Owner<'_>,
    step: Step,
) -> Result<()> {
    let Profile { sketch, drawn } = profile;
    let maker = owner.maker;
    let far = sketch.points.iter().try_fold([0.0_f64; 2], |far, point| {
        ensure!(
            point.iter().all(|value| value.metres() >= 0.0),
            "the profile must lie in the first quarter"
        );
        Ok([far[0].max(point[0].metres()), far[1].max(point[1].metres())])
    })?;
    let Driven { size, id } = depth;
    let depth = size.metres();

    let object = archive.open("moExtrusion_c");
    let stamp = maker.stamp;
    head(
        archive,
        &Head {
            name: owner.name,
            family: Head::BOSS,
            id: maker.id,
            parents: &[drawn],
            stamp,
        },
    );
    archive.zeros(6);
    archive.u16(1);
    archive.u16(0);
    archive.u16(1);
    archive.refer(step.object);
    archive.zeros(6);
    archive.u32(1);
    archive.u32(step.body);
    archive.words(&[3, 0, 1]);
    archive.u16(1);
    archive.u16(1);

    archive.open("moPerBodyChooserData_c");
    archive.u16(2);
    let sides = |from: CurveId, step: isize| {
        let count = sketch.curves.len() as isize;
        (0..count)
            .map(move |turn| CurveId((from.0 as isize + turn * step).rem_euclid(count) as usize))
    };
    let last = CurveId(sketch.curves.len() - 1);
    for (end, step) in [(End::Start, -1), (End::Far, 1)] {
        let faces: Vec<_> = sides(last, step)
            .map(|side| Face::Side(maker, side))
            .collect();
        names.face_ref(archive, FaceUse::Face, Face::End(maker, end), &[&faces]);
    }
    // no edges, and one body
    archive.u16(0);
    archive.u16(1);
    box_around(
        archive,
        object,
        [0.0; 3],
        [far[0], far[1], depth],
        Boxed::Added,
    );
    archive.open("moPMarkRecord_c");
    archive.u32(step.mark);
    archive.zeros(62);

    end_spec(archive, EndCondition::Blind);
    display(archive, Display::Depth, "D1", depth, id);
    from_end(archive, EndCondition::Blind);
    Ok(())
}

/// The left wall and its neighbours in the solid at the selected step
#[derive(Debug, Clone, Copy)]
pub(super) struct Wall {
    pub face: Face,
    pub around: [Face; 4],
}

/// The body that a cut changes
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// The body before the cut
    pub before: Step,
    /// The body after it
    pub after: Step,
    /// The wall retained by the cut
    pub wall: Wall,
    /// The depth of the boss
    pub thickness: Millimetres,
}

/// Writes a cut from the sketch plane into the body, and gives its object for a pattern
pub fn cut(
    archive: &mut Archive,
    names: &mut Names,
    profile: Profile<'_>,
    reach: Reach<Driven>,
    owner: &Owner<'_>,
    target: Target,
) -> Result<Object> {
    let Profile { sketch, drawn } = profile;
    let maker = owner.maker;
    let bounds = |at: usize| -> Result<([f64; 2], [f64; 2])> {
        let reach = match sketch.curves[at] {
            Curve::Line(from, _) => return sketch.at(from).map(|p| (p.map(metres), p.map(metres))),
            Curve::Circle { centre, radius, .. } => {
                (sketch.at(centre)?.map(metres), radius.metres())
            }
        };
        let ([x, y], radius) = reach;
        Ok(([x - radius, y - radius], [x + radius, y + radius]))
    };
    let (mut low, mut high) = bounds(0)?;
    for at in 1..sketch.curves.len() {
        let (from, to) = bounds(at)?;
        low = [0, 1].map(|x| low[x].min(from[x]));
        high = [0, 1].map(|x| high[x].max(to[x]));
    }
    let Target {
        before,
        after,
        wall: retained,
        thickness,
    } = target;
    let boss = retained.face.maker();

    let object = archive.open("moICE_c");
    let stamp = maker.stamp;
    head(
        archive,
        &Head {
            name: owner.name,
            family: Head::CUT,
            id: maker.id,
            parents: &[drawn],
            stamp,
        },
    );
    archive.zeros(6);
    archive.u16(1);
    archive.u16(0);
    archive.u16(1);
    archive.refer(after.object);
    archive.u32(1);
    archive.u16(1);
    archive.refer(before.object);
    archive.u16(0);
    archive.u32(1);
    archive.u32(after.body);
    archive.words(&[3, 1]);
    archive.u16(1);

    let upper = matches!(reach, Reach::FromTop(_) | Reach::ThroughFromTop);
    let (start_face, far_face) = if upper {
        (Face::End(boss, End::Far), Face::End(boss, End::Start))
    } else {
        (Face::End(boss, End::Start), Face::End(boss, End::Far))
    };
    archive.open("moCompSolidBody_c");
    unit(archive, before.body, before.body);
    names.wall(archive, FaceUse::Body, retained);
    archive.u32(1);
    archive.u32(before.body);
    archive.u32(boss.id);
    archive.words(&[0, 0, 1]);
    archive.u16(1);
    archive.u16(1);

    // the bodies that the cut can leave behind: the first wall of the cut names it, and then the same side as before
    archive.open("moPerBodyChooserData_c");
    archive.u16(2);
    let wall = |curve| Face::CutSide(maker, CurveId(curve));
    let inner = match reach {
        Reach::Blind(d) | Reach::FromTop(d) if d.size == thickness => far_face,
        Reach::Blind(_) | Reach::FromTop(_) => Face::CutFloor(maker),
        Reach::Through | Reach::ThroughFromTop => far_face,
    };
    if sketch.curves.len() == 1 {
        // a round wall has one loop at each end
        let loops: [&[Face]; 2] = [&[inner], &[start_face]];
        names.face_ref(archive, FaceUse::Face, wall(0), &loops);
    } else {
        // reversing the starting cap also reverses which side comes next around the wall
        let previous = wall(sketch.curves.len() - 1);
        let ring = if upper {
            [start_face, wall(1), inner, previous]
        } else {
            [start_face, previous, inner, wall(1)]
        };
        names.face_ref(archive, FaceUse::Face, wall(0), &[&ring]);
    }
    names.wall(archive, FaceUse::Face, retained);
    archive.u16(0);
    archive.u16(1);
    let depth = match reach {
        Reach::Blind(depth) | Reach::FromTop(depth) => depth.size,
        Reach::Through | Reach::ThroughFromTop => thickness,
    };
    box_around(
        archive,
        object,
        [
            low[0],
            low[1],
            if upper {
                thickness.metres() - depth.metres()
            } else {
                0.
            },
        ],
        [
            high[0],
            high[1],
            if upper {
                thickness.metres()
            } else {
                depth.metres()
            },
        ],
        Boxed::Removed,
    );
    archive.open("moPMarkRecord_c");
    archive.u32(after.mark);
    archive.zeros(62);

    match reach {
        Reach::Blind(Driven { size, id }) | Reach::FromTop(Driven { size, id }) => {
            let condition = if upper {
                EndCondition::Blind
            } else {
                EndCondition::ReversedBlind
            };
            end_spec(archive, condition);
            display(archive, Display::Depth, "D1", size.metres(), id);
            from_end(archive, condition);
        }
        Reach::Through | Reach::ThroughFromTop => {
            let condition = if upper {
                EndCondition::Through
            } else {
                EndCondition::ReversedThrough
            };
            end_spec(archive, condition);
            archive.zeros(2);
            from_end(archive, condition);
        }
    }
    Ok(object)
}

fn metres(value: Millimetres) -> f64 {
    value.metres()
}

/// What a fillet or a chamfer works on
#[derive(Debug, Clone, Copy)]
pub struct Corners<'a> {
    /// Each upright edge of the boss, by the sides before and after it
    pub edges: &'a [[CurveId; 2]],
    /// The boss
    pub boss: Maker,
    /// The body after this step
    pub step: Step,
}

impl Corners<'_> {
    /// The two faces of an edge and then the faces at its ends
    fn faces(&self, edge: [CurveId; 2]) -> [Face; 4] {
        let [before, after] = edge.map(|curve| Face::Side(self.boss, curve));
        let [start, far] = [End::Start, End::Far].map(|end| Face::End(self.boss, end));
        [before, after, start, far]
    }

    /// Writes the head of a fillet or a chamfer and its list of picked edges
    fn open(
        &self,
        archive: &mut Archive,
        names: &mut Names,
        owner: &Owner<'_>,
        (class, kind): (&str, u32),
    ) -> Result<Vec<Object>> {
        let Self { edges, step, .. } = self;
        ensure!(!edges.is_empty(), "{} needs an edge", owner.name);
        let maker = owner.maker;
        let count = edges.len();
        let object = archive.open(class);
        head(
            archive,
            &Head {
                name: owner.name,
                family: Head::SKETCH,
                id: maker.id,
                parents: &[],
                stamp: maker.stamp,
            },
        );
        archive.zeros(14);
        archive.refer(step.object);
        archive.words(&[0, kind]);
        archive.zeros(10);
        archive.u32(1);
        archive.zeros(16);
        archive.u32(1);

        archive.open("moPMarkRecord_c");
        archive.words(&[step.mark, step.body, 1, step.body]);
        archive.zeros(16);
        archive.u32(count as u32);
        archive.zeros(30);
        archive.u32(count as u32 + 1);
        archive.open("moSurfaceIdRep_c");
        archive.refer(object);
        names.maker(archive, maker);
        for place in 0..count {
            archive.open("moFilletSurfIdRep_c");
            archive.refer(object);
            names.maker(archive, maker);
            archive.u32(place as u32 + 1);
        }
        archive.u16(count as u16);
        let objects: Vec<Object> = edges
            .iter()
            .map(|edge| names.edge_ref(archive, self.faces(*edge)))
            .collect();
        archive.zeros(6);

        archive.open("suObList");
        archive.u16(count as u16);
        for edge in &objects {
            component(archive, "moCompEdge_c", Some((step.body, 0)));
            archive.refer(*edge);
            archive.zeros(62);
        }
        Ok(objects)
    }
}

/// The last bytes of a fillet and a chamfer, which differ in two words
fn blend_end(archive: &mut Archive, own: [u32; 2]) {
    archive.u32(6);
    archive.u16(0);
    archive.words(&[0x5230, 0x19, 0x5b2d]);
    archive.words(&own);
    archive.zeros(14);
}

/// Writes a fillet with one radius
pub fn fillet(
    archive: &mut Archive,
    names: &mut Names,
    corners: Corners<'_>,
    radius: Driven,
    owner: &Owner<'_>,
) -> Result<()> {
    let maker = owner.maker;
    let Driven { size, id } = radius;
    let radius = size.metres();
    let Corners { edges, step, .. } = corners;
    let count = edges.len() as u32;
    let objects = corners.open(archive, names, owner, ("Fillet_c", 3))?;
    for _ in 0..3 {
        archive.open("suObList");
        archive.u16(0);
    }
    archive.zeros(12);

    archive.open("suObList");
    archive.u16(1);
    archive.open("edgeRadiusObject_c");
    display(archive, Display::Radius, "D1", radius, id);

    component(archive, "moCompEdge_c", None);
    archive.refer(objects[0]);
    archive.zeros(66);
    archive.byte(1);
    archive.open("suObList");
    archive.u16(0);
    archive.zeros(22);
    archive.f64s([0.5, 0.5]);
    archive.zeros(20);
    archive.u32(count);
    for (place, edge) in edges.iter().enumerate() {
        component(archive, "moCompFace_c", Some((step.body, step.body)));
        let [a, b, start, far] = corners.faces(*edge);
        // counter-clockwise as seen from outside, from the start face
        names.face_ref(
            archive,
            FaceUse::Face,
            Face::Blend(maker, place),
            &[&[start, b, far, a]],
        );
        archive.zeros(2);
        component(archive, "moCompEdge_c", Some((step.body, step.body)));
        names.edge_ref(archive, corners.faces(*edge));
        archive.zeros(62);
    }
    archive.zeros(10);
    archive.unset(8);
    archive.zeros(8);
    archive.u32(count);
    for (place, edge) in edges.iter().enumerate() {
        archive.u32(0);
        archive.u32(u32::from(place == 0));
        archive.f64s([radius]);
        component(archive, "moCompEdge_c", Some((step.body, step.body)));
        names.edge_ref(archive, corners.faces(*edge));
        archive.zeros(62);
    }
    blend_end(archive, [0x58b7, 0x59d1]);
    Ok(())
}

/// Writes a chamfer that takes the same length off both faces
///
/// Its record has one length and no angle, which is the form with equal distances
pub fn chamfer(
    archive: &mut Archive,
    names: &mut Names,
    corners: Corners<'_>,
    size: Driven,
    owner: &Owner<'_>,
) -> Result<()> {
    let body = corners.step.body;
    corners.open(archive, names, owner, ("Chamfer_c", 0))?;
    // no picked faces and no picked loops
    for _ in 0..2 {
        archive.open("suObList");
        archive.u16(0);
    }
    display(archive, Display::Depth, "D1", size.size.metres(), size.id);
    // only the edge that carries the dimension comes here. The list of picked edges has the others
    archive.zeros(2);
    // the length runs along the first of the two faces, which says nothing here because both lengths are equal
    for byte in [1, 0x0a, 0x01] {
        archive.byte(byte);
    }
    component(archive, "moCompEdge_c", Some((body, body)));
    names.edge_ref(archive, corners.faces(corners.edges[0]));
    archive.zeros(66);
    archive.u32(1);
    blend_end(archive, [0x58b6, 0x59cf]);
    archive.zeros(6);
    Ok(())
}

/// One direction of a pattern, along a straight edge of the boss that starts at the origin
#[derive(Debug, Clone, Copy)]
pub struct Course {
    /// Where it goes
    pub axis: Axis,
    /// The length of the edge
    pub length: Millimetres,
    /// The number of places, and the id of that dimension
    pub count: (u32, u32),
    /// The distance between two places
    pub spacing: Driven,
}

/// What a pattern copies, and the bodies before and after it
#[derive(Debug, Clone, Copy)]
pub struct Copying {
    /// The object of the cut in the tree
    pub seed: Object,
    /// The wall retained by the pattern
    pub wall: Wall,
    /// The number of sides of the boss
    pub sides: usize,
    /// The body before the pattern
    pub before: Step,
    /// The body after it
    pub after: Step,
}

/// Writes a pattern of one cut
pub fn pattern(
    archive: &mut Archive,
    names: &mut Names,
    courses: &[Course],
    copying: Copying,
    owner: &Owner<'_>,
) {
    let Copying {
        seed,
        wall,
        sides,
        before,
        after,
    } = copying;
    let boss = wall.face.maker();
    let maker = owner.maker;
    archive.open("moLPattern_c");
    head(
        archive,
        &Head {
            name: owner.name,
            family: Head::SKETCH,
            id: maker.id,
            parents: &[],
            stamp: maker.stamp,
        },
    );
    archive.zeros(6);
    archive.u16(1);
    archive.u16(0);
    archive.u16(1);
    archive.refer(after.object);
    archive.u32(1);
    archive.u16(1);
    archive.refer(before.object);
    archive.u16(0);
    archive.u32(1);
    archive.u32(after.body);
    // most patterns have a zero where an extrusion has a three
    archive.words(&[0, 1]);
    archive.u16(1);
    archive.open("moCompSolidBody_c");
    unit(archive, before.body, before.body);
    names.wall(archive, FaceUse::Body, wall);
    archive.u32(1);
    archive.u32(before.body);
    archive.words(&[boss.id, 0, 0, 1]);
    // no choice between bodies
    archive.u16(0);
    archive.u16(1);
    archive.zeros(18);
    archive.u32(1);
    archive.open("moPMarkRecord_c");
    archive.u32(after.mark);
    archive.zeros(62);

    archive.open("suObList");
    archive.u16(1);
    archive.refer(seed);
    archive.open("suObList");
    archive.u16(0);
    archive.u32(1);
    archive.u16(0);
    archive.u16(1);
    archive.zeros(3);
    // no bodies, because it copies a feature
    archive.open("suObList");
    archive.u16(0);
    // the notes say that eight, eight and four bytes in here are set, and not which
    archive.zeros(192);
    archive.open("suObList");
    archive.u16(0);
    archive.zeros(11);

    for (at, course) in courses.iter().enumerate() {
        let (count, id) = course.count;
        display(
            archive,
            Display::Count(count),
            &format!("D{}", at + 1),
            0.0,
            id,
        );
        let Driven { size, id } = course.spacing;
        display(
            archive,
            Display::Depth,
            &format!("D{}", at + 3),
            size.metres(),
            id,
        );
    }
    // no direction is reversed
    archive.u32(0);
    archive.u16(0);
    for course in courses {
        names.edge_line(archive, course, (boss, sides), before);
    }
    if courses.len() == 1 {
        archive.u16(0);
    }
    archive.zeros(13);
    archive.words(&[1, 1]);
    archive.zeros(12);
    archive.zeros(9);
}

/// The density of water in kg/m3, because the part names no material
pub const DENSITY: f64 = 1000.0;

/// The body that a part has at the end
#[derive(Debug, Clone, Copy)]
pub struct Saved {
    /// The id of the body
    pub body: u32,
    /// The wall after the last step
    pub wall: Wall,
}

/// Writes the material with one body, and then the record that names that body
pub fn material(archive: &mut Archive, names: &mut Names, saved: &Saved) {
    /// A light grey
    const COLOUR: u32 = 0x00d0_d0d0;
    let Saved { body, wall } = *saved;
    archive.open("moMaterial_c");
    archive.open("moDensityParameter_c");
    archive.u16(0);
    archive.words(&[0, 0x4000_0000, u32::MAX, 0]);
    archive.text("");
    archive.u16(0);
    archive.f64s([DENSITY]);
    archive.byte(0);
    // no data from a library of materials
    archive.u16(0);
    archive.words(&[1, 0]);

    // the look of the body, with no appearance file. The order of the six shares has no source, so they are all equal
    archive.words(&[COLOUR, 0, COLOUR]);
    archive.text("");
    archive.text("");
    archive.f64s([0.5; 6]);
    archive.zeros(24);
    archive.text("");
    archive.words(&[0, 0]);
    archive.text("");
    archive.u32(0);
    archive.text("");
    archive.words(&[0, 0]);
    archive.text("");
    archive.zeros(20);

    archive.open("moCompSolidBody_c");
    unit(archive, body, body);
    names.wall(archive, FaceUse::Body, wall);
    archive.words(&[1, body, u32::MAX, 0, 0, 0, wall.face.maker().id, 0]);
}

/// A face or an edge of a body, up to its name
fn component(archive: &mut Archive, class: &str, bodies: Option<(u32, u32)>) {
    archive.open(class);
    let (made, kept) = bodies.unwrap_or_default();
    unit(archive, made, kept);
    archive.byte(0);
}

// §2.3 specifies two equal f64 sentinels here, independent of document identity
fn selection(a: &mut Archive, count: u32, selector: u32) {
    a.words(&[1, 0, count, selector << 8, 0]);
    a.f64s([f64::from_bits(0x54b2_49ad_2594_c37d); 2]);
    a.u16(0);
}

pub fn unit(a: &mut Archive, made: u32, kept: u32) {
    a.open("moUnitComponent_c");
    a.u16(2);
    a.zeros(5);
    a.words(&[made, kept]);
    a.zeros(28);
    a.unset(16);
    a.zeros(20);
}

/// The first bytes of a component that a mate refers to
pub(super) fn unit_lead(a: &mut Archive) {
    a.open("moUnitComponent_c");
    a.u16(2);
    a.zeros(41);
}

#[derive(Clone, Copy)]
enum EndCondition {
    Blind,
    ReversedBlind,
    ReversedThrough,
    Through,
}

fn end_spec(a: &mut Archive, end: EndCondition) {
    a.open("moEndSpec_c");
    let through = u32::from(matches!(
        end,
        EndCondition::ReversedThrough | EndCondition::Through
    ));
    let reversed = u32::from(matches!(
        end,
        EndCondition::ReversedBlind | EndCondition::ReversedThrough
    ));
    a.u16(0);
    a.words(&[1, 0, reversed]);
    a.u16(0);
    a.words(&[through, 0]);
}

fn from_end(a: &mut Archive, end: EndCondition) {
    a.u16(0);
    a.byte(1);
    a.zeros(2);
    a.byte(1);
    a.zeros(58);
    a.u32(1);
    a.zeros(8);
    a.open("moFromEndSpec_c");
    a.zeros(28);
    a.u32(match end {
        EndCondition::Blind | EndCondition::ReversedBlind => u32::MAX,
        EndCondition::ReversedThrough | EndCondition::Through => 1,
    });
    a.u32(0);
}

#[derive(Clone, Copy)]
enum Display {
    Depth,
    Radius,
    Count(u32),
    /// The angle of a mate, whose value is in radians
    Angle,
}

/// Writes the dimension of a distance mate, in metres
pub(super) fn mate_distance(a: &mut Archive, metres: f64, id: u32) {
    display(a, Display::Depth, "D1", metres, id);
}

/// Writes the dimension of an angle mate
pub(super) fn mate_angle(a: &mut Archive, radians: f64, id: u32) {
    display(a, Display::Angle, "D1", radians, id);
}

// only the feature parameters need a display handle, use no style or placement data
fn display(a: &mut Archive, kind: Display, name: &str, metres: f64, id: u32) {
    let display = match kind {
        Display::Depth => "moDisplayDistanceDim_c",
        Display::Radius => "moDisplayRadialDim_c",
        Display::Count(_) => "moDisplayDim_c",
        Display::Angle => "moDisplayAngularDim_c",
    };
    a.open(display);
    a.zeros(151);
    a.words(&[1, id]);
    a.zeros(261);
    a.text("");
    a.zeros(132);
    dimension(a, kind, name, metres, id);
    a.open("moFavoriteHandle_c");
    for (size, strings) in [(206, 4), (92, 2), (12, 1), (40, 1)] {
        a.zeros(size);
        for _ in 0..strings {
            a.text("");
        }
    }
    a.zeros(50);
}

/// Writes a dimension with its handle and its value, or refers to it if an equation or a feature has already written it
fn dimension(a: &mut Archive, kind: Display, name: &str, metres: f64, id: u32) {
    if let Some(written) = a.dimensions.get(&id).copied() {
        a.refer(written);
        return;
    }
    // the placement after a count is shorter
    let (class, value, placement) = match kind {
        Display::Depth => ("ParallelPlaneDistanceDim_c", Value::Metres(metres), 262),
        Display::Radius => ("ThreeDRadiusDim_c", Value::Metres(metres), 262),
        Display::Count(count) => ("moNumberDim_c", Value::Count(count), 234),
        Display::Angle => ("AngleDim_c", Value::Radians(metres), 262),
    };
    let handle = a.open("moFeatureDimHandle_c");
    a.dimensions.insert(id, handle);
    a.zeros(42);
    a.unset(16);
    a.zeros(35);
    a.unset(4);
    a.zeros(6);
    a.open(class);
    a.u32(1);
    a.parameter(name, value, id);
    a.zeros(84);
    for _ in 0..4 {
        a.text("");
    }
    a.zeros(placement);
    a.text("");
    a.zeros(40);
    a.text("");
}

/// Links an equation to a size of a feature
pub fn link(archive: &mut Archive, size: SizeId, metres: f64, id: u32) {
    let kind = match size.owner() {
        graph::Owner::Round => Display::Radius,
        _ => Display::Depth,
    };
    dimension(archive, kind, &size.label(), metres, id);
}

/// A stored seed body with a mark for rollback to the start of replay
pub fn imported(a: &mut Archive, maker: Maker, step: Step) {
    a.open("moBaseBody_c");
    head(
        a,
        &Head {
            name: "Imported1",
            family: Head::SKETCH,
            id: maker.id,
            stamp: maker.stamp,
            parents: &[],
        },
    );
    a.zeros(6);
    a.u16(1);
    a.u16(0);
    a.u16(1);
    a.refer(step.object);
    a.zeros(6);
    a.words(&[1, step.body, 3, 0, 1]);
    a.u16(0);
    a.u16(1);
    a.zeros(18);
    a.u32(1);
    a.open("moPMarkRecord_c");
    a.words(&[step.mark, 1, 0, 0, 0, step.body, 0, step.body, 0, 0, 0, 0]);
    a.text("");
    a.u32(step.body);
    a.text("Imported1");
}
