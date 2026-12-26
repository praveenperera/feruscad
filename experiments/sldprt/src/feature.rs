//! Writes the boss, the cut and the fillet, and the names of the faces and edges that they use

use eyre::{Result, bail, ensure};

use crate::archive::{Archive, Object};
use crate::ir::{Curve, CurveId, Fillet, Millimetres, Sketch, UprightEdge};
use crate::sketch::{
    DISPLAY_END, DISPLAY_HANDLE, LENGTH_KIND, RADIUS_KIND, display, favourite, shown_value,
};

/// The program version that the file claims, which decides the layout of the objects
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// The format number: 14000 is SOLIDWORKS 2021
    pub number: u32,
    /// A counter that goes up with each change of the part
    pub revision: u32,
}

/// The version of the seed, whose streams stay in the file
pub const VERSION: Version = Version {
    number: 14000,
    revision: 126,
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

    /// The Windows file time, high word first as in a feature
    fn file_time(self) -> [u32; 2] {
        let ticks = u64::from(self.0) * 10_000_000 + 116_444_736_000_000_000;
        [(ticks >> 32) as u32, ticks as u32]
    }
}

/// Gives out the ids of features and dimensions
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
    /// What the feature does, as four fixed bytes
    pub family: [u8; 4],
    /// Its id
    pub id: u32,
    /// The sketches it uses
    pub parents: &'a [Object],
    /// When it was made
    pub stamp: Stamp,
}

impl Head<'_> {
    /// A sketch or another feature without an operation
    pub const SKETCH: [u8; 4] = [0, 0, 0, 0x40];
    const BOSS: [u8; 4] = [0x40, 1, 0, 0x40];
    const CUT: [u8; 4] = [0xca, 1, 2, 0x40];
}

/// Writes the fields that each feature starts with
pub fn head(archive: &mut Archive, head: &Head<'_>) {
    archive.open("moNodeName_c");
    archive.text(head.name);
    archive.raw("0*4");
    archive.u32(u32::from_le_bytes(head.family));
    archive.u32(head.id);
    archive.raw("0*4");
    archive.text("");
    archive.raw("0*6");
    archive.u16(head.parents.len() as u16);
    for parent in head.parents {
        archive.refer(*parent);
    }
    archive.raw("0*12");
    archive.u32(VERSION.revision);
    archive.raw("0*5");
    archive.u32(VERSION.number);
    archive.raw("b5 d7 1e 0");
    archive.u32(VERSION.number);
    archive.raw("0*8 b5 d7 1e 0*3");
    archive.text("");
    archive.raw("0 ff ff 0*2 03 ff*8 0*2 80 bf 0*14 05 0*9 ff*4");
    for word in head.stamp.file_time() {
        archive.u32(word);
    }
    archive.raw("02 0 6c e2 04 0 01");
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
    /// A rounded face over the edge with this place in the fillet
    Round(Maker, usize),
}

/// One end of a boss
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// On the sketch plane
    Start,
    /// Across from the sketch plane
    Far,
}

/// The document that a name belongs to. The first name holds it, and the others refer to it
#[derive(Debug, Clone)]
pub struct Names {
    document: String,
    stamp: Stamp,
    object: Option<Object>,
}

impl Names {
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
            archive.raw("02 0*2");
            archive.u32(self.stamp.unix());
            for _ in 0..3 {
                archive.text("");
            }
            archive.raw("0*18");
            archive.text("Default");
            archive.raw("0*12");
        }
        archive.u32(maker.id);
        archive.u32(maker.stamp.unix());
    }

    fn face(&mut self, archive: &mut Archive, face: Face) {
        let (class, maker) = match face {
            Face::End(maker, _) => ("moEndFaceSurfIdRep_c", maker),
            Face::Side(maker, _) => ("moFromSktEntSurfIdRep_c", maker),
            Face::CutSide(maker, _) => ("moFromSktEnt3IntSurfIdRep_c", maker),
            Face::Round(maker, _) => ("moFilletSurfIdRep_c", maker),
        };
        archive.open(class);
        archive.raw("0*2");
        self.maker(archive, maker);
        match face {
            Face::End(_, end) => {
                archive.u32(u32::from(end == End::Far));
                archive.u32(0);
            }
            Face::Side(_, curve) => archive.u32(curve.0 as u32 + 1),
            Face::CutSide(_, curve) => {
                archive.u32(curve.0 as u32 + 1);
                archive.raw("ff*4 0*4");
            }
            Face::Round(_, place) => archive.u32(place as u32 + 1),
        }
    }

    /// Names a face by itself and the faces along each of its loops
    ///
    /// A side has one loop. The wall of a through hole has two, one at each end
    fn face_ref(&mut self, archive: &mut Archive, purpose: FaceUse, face: Face, loops: &[&[Face]]) {
        archive.open("moFaceRef_c");
        archive.raw("01 0*7");
        // the count has the face, its neighbours, the gaps between the loops and one more for the end
        let neighbours: usize = loops.iter().map(|faces| faces.len()).sum();
        archive.u32((1 + neighbours + loops.len()) as u32);
        archive.raw(match purpose {
            FaceUse::Body => "0*8",
            FaceUse::Face => "0 03 0*6",
        });
        archive.raw("7d c3 94 25 ad 49 b2 54 7d c3 94 25 ad 49 b2 54 0*2");
        self.face(archive, face);
        for (place, faces) in loops.iter().enumerate() {
            if place > 0 {
                archive.u16(0);
            }
            faces.iter().for_each(|face| self.face(archive, *face));
        }
        archive.raw("0*10");
        archive.u32(VERSION.number);
        archive.raw("0*8");
    }

    /// Names an edge by its two faces and then the faces at its ends
    fn edge_ref(&mut self, archive: &mut Archive, faces: [Face; 4]) -> Object {
        let object = archive.open("moEdgeRef_c");
        archive.raw("01 0*7 04 0*4 02 0*6 7d c3 94 25 ad 49 b2 54 7d c3 94 25 ad 49 b2 54 0*2");
        faces.iter().for_each(|face| self.face(archive, *face));
        archive.raw("0*8");
        archive.u32(VERSION.number);
        archive.raw("0*4");
        object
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

fn display_tail(archive: &mut Archive) {
    archive.raw("01 0*2 01 0*58 01 0*11");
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
    archive.raw(match boxed {
        Boxed::Added => "0*8 01 0*9",
        Boxed::Removed => "0*14",
    });
    archive.refer(owner);
    archive.raw("01 0 01 0*3");
    archive.refer(owner);
    archive.raw("0*8 01 0*7 01 0*3");
}

/// Writes the boss over `profile`
pub fn boss(
    archive: &mut Archive,
    ids: &mut Ids,
    names: &mut Names,
    profile: (&Sketch, Object),
    depth: Millimetres,
    maker: Maker,
    step: Step,
) -> Result<()> {
    let (sketch, drawn) = profile;
    let far = sketch.points.iter().try_fold([0.0_f64; 2], |far, point| {
        ensure!(
            point.iter().all(|value| value.metres() >= 0.0),
            "the profile must lie in the first quarter"
        );
        Ok([far[0].max(point[0].metres()), far[1].max(point[1].metres())])
    })?;
    let depth = depth.metres();
    ensure!(depth > 0.0, "a boss needs a depth");

    let object = archive.open("moExtrusion_c");
    let stamp = maker.stamp;
    head(
        archive,
        &Head {
            name: "Boss-Extrude1",
            family: Head::BOSS,
            id: maker.id,
            parents: &[drawn],
            stamp,
        },
    );
    archive.raw("0*13 01 0*3 01 0");
    archive.refer(step.object);
    archive.raw("0*6 01 0*3");
    archive.u32(step.body);
    archive.raw("03 0*7 01 0*3 01 0 01 0");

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
    archive.raw("0*2 01 0");
    box_around(
        archive,
        object,
        [0.0; 3],
        [far[0], far[1], depth],
        Boxed::Added,
    );
    archive.open("moPMarkRecord_c");
    archive.u32(step.mark);
    archive.raw("0*62");

    archive.open("moEndSpec_c");
    archive.raw("0*2 01 0*21");
    display(archive, "moDisplayDistanceDim_c", 0);
    archive.raw("0*24 12");
    archive.raw(DISPLAY_END);
    archive.open("moFeatureDimHandle_c");
    archive.raw(DISPLAY_HANDLE);
    archive.open("ParallelPlaneDistanceDim_c");
    archive.raw("01 0*3");
    feature_length(archive, "D1", depth, ids.take(), "0*16");
    archive.f64s([far[0], far[1], 0.0, far[0], far[1], depth]);
    archive.raw("0*24 01 0*17");
    archive.f64s([1.0]);
    // the plane of the label, as a rotation, a shift and a scale
    archive.f64s([1.0, 0.0, 0.0]);
    archive.raw("01 0 01");
    archive.f64s([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, -far[0], 0.0, -far[1], 1.0,
    ]);
    archive.raw("0*3 01 0 01 0*3");
    for _ in 0..4 {
        archive.text("");
    }
    archive.f64s([1.0, 0.0, 0.0, 0.5, 0.004, 0.0, -1.0]);
    archive.f64s([0.0; 7]);
    archive.f64s([-depth, 0.0, 0.0, -depth]);
    archive.raw("0*42 05 0 02 0 02 0 02 0");
    archive.f64s([0.0, -1.0]);
    shown_value(archive, "0*36 02 0 02 0 27 04 0 80 0*8", depth);
    favourite(archive, LENGTH_KIND, "0*50 0*2");
    display_tail(archive);
    archive.open("moFromEndSpec_c");
    archive.raw("0*28 ff*4 0*4");
    Ok(())
}

fn feature_length(archive: &mut Archive, name: &str, metres: f64, id: u32, gap: &'static str) {
    archive.open("moLengthParameter_c");
    archive.open("moNodeName_c");
    archive.text(name);
    archive.raw("0*7 40 ff*4 0*4");
    archive.text("");
    archive.raw("0*2");
    archive.f64s([metres]);
    archive.raw("0*3");
    archive.u32(id);
    archive.raw(gap);
}

/// The body that a cut changes
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// The body before the cut
    pub before: Step,
    /// The body after it
    pub after: Step,
    /// The boss that made the body
    pub boss: Maker,
}

/// Writes a cut through all of the body, over a profile of one circle
pub fn cut_through_all(
    archive: &mut Archive,
    names: &mut Names,
    profile: (&Sketch, Object),
    depth: Millimetres,
    maker: Maker,
    target: Target,
) -> Result<()> {
    let (sketch, drawn) = profile;
    let [Curve::Circle { centre, start }] = sketch.curves[..] else {
        bail!("the hole must be one circle")
    };
    let (centre, start) = (sketch.at(centre)?, sketch.at(start)?);
    let [dx, dy] = [0, 1].map(|axis| start[axis].metres() - centre[axis].metres());
    let radius = (dx * dx + dy * dy).sqrt();
    let Target {
        before,
        after,
        boss,
    } = target;

    let object = archive.open("moICE_c");
    let stamp = maker.stamp;
    head(
        archive,
        &Head {
            name: "Cut-Extrude1",
            family: Head::CUT,
            id: maker.id,
            parents: &[drawn],
            stamp,
        },
    );
    archive.raw("0*13 01 0*3 01 0");
    archive.refer(after.object);
    archive.raw("01 0*3 01 0");
    archive.refer(before.object);
    archive.raw("0*2 01 0*3");
    archive.u32(after.body);
    archive.raw("03 0*3 01 0*3 01 0");

    // the last side of the boss names the body, with the faces around it. They run counter-clockwise as seen from
    // outside, and start at the start face
    let side = |curve| Face::Side(boss, CurveId(curve));
    let (start_face, far_face) = (Face::End(boss, End::Start), Face::End(boss, End::Far));
    let kept = side(3);
    let around = [start_face, side(0), far_face, side(2)];
    archive.open("moCompSolidBody_c");
    archive.open("moUnitComponent_c");
    archive.raw("02 0*6");
    archive.u32(before.body);
    archive.u32(before.body);
    archive.raw("0*28 ff*16 0*20");
    names.face_ref(archive, FaceUse::Body, kept, &[&around]);
    archive.u32(1);
    archive.u32(before.body);
    archive.u32(boss.id);
    archive.raw("0*8 01 0*3 01 0 01 0");

    // the bodies that the cut can leave behind: the wall of the hole names it, and then the same side as before
    archive.open("moPerBodyChooserData_c");
    archive.u16(2);
    let wall = Face::CutSide(maker, CurveId(0));
    names.face_ref(archive, FaceUse::Face, wall, &[&[far_face], &[start_face]]);
    names.face_ref(archive, FaceUse::Face, kept, &[&around]);
    archive.raw("0*2 01 0");
    let [x, y] = centre.map(Millimetres::metres);
    let far = [x + radius, y + radius, depth.metres()];
    box_around(
        archive,
        object,
        [x - radius, y - radius, 0.0],
        far,
        Boxed::Removed,
    );
    archive.open("moPMarkRecord_c");
    archive.u32(after.mark);
    archive.raw("0*62");

    archive.open("moEndSpec_c");
    // a cut goes against the normal of its sketch unless it is reversed, and the boss lies along that normal
    archive.raw("0*2 01 0*7 01 0*5 01 0*7");
    // no depth dimension for either direction
    archive.raw("0*4");
    display_tail(archive);
    archive.open("moFromEndSpec_c");
    archive.raw("0*28 01 0*7");
    Ok(())
}

/// Writes a fillet with one radius on upright edges of `boss`
pub fn fillet(
    archive: &mut Archive,
    ids: &mut Ids,
    names: &mut Names,
    (sketch, fillet): (&Sketch, &Fillet),
    depth: Millimetres,
    maker: Maker,
    (boss, step, mark): (Maker, Step, u32),
) -> Result<()> {
    let radius = fillet.radius.metres();
    ensure!(
        radius > 0.0 && !fillet.edges.is_empty(),
        "a fillet needs a radius and an edge"
    );
    let corner = |edge: &UprightEdge| {
        let curve = |id: CurveId| sketch.curves.get(id.0).copied();
        let (Some(Curve::Line(a, b)), Some(Curve::Line(c, d))) = (curve(edge.0), curve(edge.1))
        else {
            bail!("an upright edge stands between two lines")
        };
        let shared = [a, b].into_iter().find(|point| *point == c || *point == d);
        match shared {
            Some(point) => sketch.at(point),
            None => bail!("the lines {} and {} don't meet", edge.0.0, edge.1.0),
        }
    };
    let corners = fillet
        .edges
        .iter()
        .map(corner)
        .collect::<Result<Vec<_>>>()?;
    let faces = |edge: &UprightEdge| {
        let (start, far) = (Face::End(boss, End::Start), Face::End(boss, End::Far));
        [
            Face::Side(boss, edge.0),
            Face::Side(boss, edge.1),
            start,
            far,
        ]
    };
    let count = fillet.edges.len();

    let object = archive.open("Fillet_c");
    let stamp = maker.stamp;
    head(
        archive,
        &Head {
            name: "Fillet1",
            family: Head::SKETCH,
            id: maker.id,
            parents: &[],
            stamp,
        },
    );
    archive.raw("0*21");
    archive.refer(step.object);
    archive.raw("0*4 03 0*13 01 0*19 01 0*3");

    archive.open("moPMarkRecord_c");
    // no kernel has built the fillet yet, so its mark is one that the stored history doesn't have
    archive.u32(step.mark + 0x13);
    archive.u32(mark);
    archive.u32(1);
    archive.u32(mark);
    archive.raw("0*16");
    archive.u32(count as u32);
    archive.raw("0*30");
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
    let edges: Vec<Object> = fillet
        .edges
        .iter()
        .map(|edge| names.edge_ref(archive, faces(edge)))
        .collect();
    archive.raw("0*6");

    // the picked edges, then empty lists
    archive.open("suObList");
    archive.u16(count as u16);
    for edge in &edges {
        component(archive, "moCompEdge_c", Some((step.body, 0)));
        archive.refer(*edge);
        archive.raw("0*62");
    }
    for _ in 0..3 {
        archive.open("suObList");
        archive.u16(0);
    }
    archive.raw("0*12");

    archive.open("suObList");
    archive.u16(1);
    archive.open("edgeRadiusObject_c");
    display(archive, "moDisplayRadialDim_c", 0);
    archive.raw("0*24 14");
    archive.raw(DISPLAY_END);
    archive.open("moFeatureDimHandle_c");
    archive.raw(DISPLAY_HANDLE);
    archive.open("ThreeDRadiusDim_c");
    archive.raw("01 0*3");
    let [x, y] = corners[0].map(Millimetres::metres);
    let top = depth.metres();
    feature_length(archive, "D1", radius, ids.take(), "0*16");
    archive.f64s([x, y, top, x, y, top]);
    archive.raw("0*26 01 0 01");
    archive.f64s([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, -x, top, -y, 1.0,
    ]);
    archive.raw("0*3 01 0 01 0*3");
    for text in ["R", "", "", ""] {
        archive.text(text);
    }
    archive.f64s([1.0, 0.0, 0.0, 0.5, 0.0, radius, -1.0]);
    archive.raw("0*130 05 0 02 0 02 0 02 0");
    archive.f64s([1.0, 0.0]);
    shown_value(archive, "0*36 02 0 02 0 27 04 0 80 0*8", radius);
    favourite(archive, RADIUS_KIND, "96 0 38 0*103");
    archive.text("");
    archive.raw("0*14");

    component(archive, "moCompEdge_c", None);
    archive.refer(edges[0]);
    archive.raw("0*66 01");
    archive.open("suObList");
    archive.raw("0*2 01 0*7 02 02 01 0*5 01 0*10 e0 3f 0*6 e0 3f 01 0*6 01 0*13");
    archive.u32(count as u32);
    for (place, edge) in fillet.edges.iter().enumerate() {
        component(archive, "moCompFace_c", Some((step.body, step.body)));
        let [a, b, start, far] = faces(edge);
        // counter-clockwise as seen from outside, from the start face
        names.face_ref(
            archive,
            FaceUse::Face,
            Face::Round(maker, place),
            &[&[start, b, far, a]],
        );
        archive.raw("0*2");
        component(archive, "moCompEdge_c", Some((step.body, step.body)));
        names.edge_ref(archive, faces(edge));
        archive.raw("0*62");
    }
    archive.raw("0*10 ff*8 0*8");
    archive.u32(count as u32);
    for (place, edge) in fillet.edges.iter().enumerate() {
        archive.u32(0);
        archive.u32(u32::from(place == 0));
        archive.f64s([radius]);
        component(archive, "moCompEdge_c", Some((step.body, step.body)));
        names.edge_ref(archive, faces(edge));
        archive.raw("0*62");
    }
    archive.raw("06 0*5 30 52 0*2 19 0*3 2d 5b 0*2 b7 58 0*2 d1 59 0*22");
    Ok(())
}

/// A face or an edge of a body, up to its name
fn component(archive: &mut Archive, class: &str, bodies: Option<(u32, u32)>) {
    archive.open(class);
    archive.open("moUnitComponent_c");
    archive.raw("02 0*6");
    let (made, kept) = bodies.unwrap_or_default();
    archive.u32(made);
    archive.u32(kept);
    archive.raw("0*28 ff*16 0*21");
}
