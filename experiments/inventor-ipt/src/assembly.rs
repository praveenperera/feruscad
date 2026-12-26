//! Assemblies: placed parts, and the constraints between their faces

use color_eyre::eyre::{Result, ensure};

use crate::{
    bytes::{Id, Writer},
    class,
    links::{Links, Target, Use},
    package::{self, Draft, Identity, Kind},
    records::{Amount, Arena, CM, LIST, Records, Ref, record_head, refs},
};

/// Place of an occurrence in its assembly
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OccurrenceId(pub usize);

/// A placed part. It is only moved, never turned, since that is all that the test needs
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// Name that the user sees
    pub name: String,
    /// Place of the part in the list of files
    pub target: usize,
    /// Where its origin lies, in millimetres
    pub origin: [f64; 3],
    /// Whether it stays where it is
    pub grounded: bool,
}

/// An axis of space
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Along x
    X,
    /// Along y
    Y,
    /// Along z
    Z,
}

/// A flat face of a part that looks along an axis or against it, by its place on that axis
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    /// The occurrence that the face belongs to
    pub of: OccurrenceId,
    /// The axis
    pub axis: Axis,
    /// Whether the face looks along the axis
    pub outward: bool,
    /// Millimetres from the origin of the part
    pub at: f64,
}

/// How two faces lie to each other
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// They touch, and look against each other
    Mate,
    /// They are level, and look the same way
    Flush,
}

/// A constraint between two faces without a gap
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraint {
    /// How they lie
    pub fit: Fit,
    /// The two faces
    pub faces: [Face; 2],
}

/// Parts and what holds them together
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    targets: Vec<Target>,
    occurrences: Vec<Occurrence>,
    constraints: Vec<Constraint>,
}

/// What Inventor stores for every assembly and this trial does not
pub const MISSING: &[&str] = &[
    "AmAppSegmentType, AmBRxSegmentType, AmBREPSegmentType, AmRxSegmentType: styles, browser and display bodies",
    "FWxDesignViewManagerType and NotebookSegmentType",
    "browser nodes, the origin planes, and all of the graphics but the place of each part",
];

impl Assembly {
    /// Takes parts whose stored places obey the constraints, and refuses all others
    pub fn new(
        targets: Vec<Target>,
        occurrences: Vec<Occurrence>,
        constraints: Vec<Constraint>,
    ) -> Result<Self> {
        for occurrence in &occurrences {
            ensure!(
                occurrence.target < targets.len(),
                "{} has no file",
                occurrence.name
            );
        }
        for Constraint { fit, faces } in &constraints {
            let [a, b] = faces;
            let height = |face: &Face| -> Result<f64> {
                let occurrence = occurrences.get(face.of.0);
                ensure!(
                    occurrence.is_some(),
                    "a constraint names an occurrence that does not exist"
                );
                Ok(
                    occurrence.map_or(0.0, |occurrence| occurrence.origin[face.axis as usize])
                        + face.at,
                )
            };
            let gap = height(a)? - height(b)?;
            let facing = match fit {
                Fit::Mate => a.outward != b.outward,
                Fit::Flush => a.outward == b.outward,
            };
            ensure!(
                a.of != b.of && a.axis == b.axis && facing && gap.abs() < 1e-9,
                "{fit:?} does not hold"
            );
        }
        Ok(Self {
            targets,
            occurrences,
            constraints,
        })
    }

    /// Writes the assembly
    pub fn write(&self, identity: Identity, name: &str) -> Result<Vec<u8>> {
        let uses = self.occurrences.iter().enumerate();
        let uses = uses.map(|(index, used)| Use {
            name: used.name.clone(),
            target: used.target,
            id: number(index),
        });
        let links = Links {
            targets: self.targets.clone(),
            uses: uses.collect(),
        };
        let drafts = vec![
            Draft {
                name: "AmDcSegment",
                kind: "AmDcSegmentType",
                token: "design",
                records: self.design(),
                foreign: None,
            },
            Draft {
                name: "AmGraphicsSegment",
                kind: "AmGRxSegmentType",
                token: "graphics",
                records: self.graphics(),
                foreign: None,
            },
        ];
        package::write(Kind::Assembly, identity, name, &links, drafts)
    }

    fn design(&self) -> Vec<(Id, Vec<u8>)> {
        let mut arena = Arena::default();
        let [folder, group] = [class::TABLE, class::CONSTRAINTS].map(|class| arena.reserve(class));
        let mut out = Records::new(arena, folder);
        let placed: Vec<_> = self
            .occurrences
            .iter()
            .enumerate()
            .map(|(index, it)| place(&mut out, index, it))
            .collect();
        let constraints: Vec<_> = self
            .constraints
            .iter()
            .enumerate()
            .map(|(index, it)| constrain(&mut out, group, index, it, &placed))
            .collect();
        let mut w = out.head(group, Ref::NULL, 0x0002_0000);
        w.i32(-1).u32(0);
        refs(&mut w, LIST, &constraints);
        refs(&mut w, LIST, &[]);
        refs(&mut w, LIST, &[]);
        out.arena.set(group, w);
        out.finish(Ref::NULL)
    }

    fn graphics(&self) -> Vec<(Id, Vec<u8>)> {
        let mut arena = Arena::default();
        for (index, occurrence) in self.occurrences.iter().enumerate() {
            let at = arena.reserve(class::PLACEMENT);
            let mut w = record_head(at);
            w.u32(0).u32(0).u8(1);
            matrix(&mut w, occurrence.origin);
            w.u8(0)
                .u8(7)
                .u32(number(index))
                .text("GRx")
                .u16(1)
                .u32(number(index))
                .u32(0)
                .u32(number(index));
            // a box around nothing, as real files store it
            for limit in [f64::MAX, f64::MIN] {
                w.f64(limit).f64(limit).f64(limit);
            }
            arena.set(at, w);
        }
        arena.finish()
    }
}

/// Number that design, graphics and links share for one occurrence
const fn number(index: usize) -> u32 {
    index as u32 + 1
}

struct Placed {
    state: Ref,
    context: Ref,
}

fn place(out: &mut Records, index: usize, occurrence: &Occurrence) -> Placed {
    let state = out.add(
        class::OCCURRENCE_STATE,
        if occurrence.grounded { 0x0200_0000 } else { 0 },
        |_| {},
    );
    let at = out.arena.reserve(class::OCCURRENCE);
    let mut w = out.head(at, Ref::NULL, 0x0002_0000);
    w.i32(-1).i32(-1);
    refs(&mut w, LIST, &[]);
    w.u32(number(index));
    refs(&mut w, LIST, &[state]);
    w.u32(0).u16(0x0200).u32(number(index)).text("DCx").u16(1);
    out.arena.set(at, w);

    let context = out.arena.reserve(class::CONTEXT);
    let mut w = record_head(context);
    w.put(&[0; 6])
        .u32(4)
        .text("DCx")
        .text(&number(index).to_string());
    w.u16(1).u32(number(index)).u32(0).u32(0);
    refs(&mut w, LIST, &[]);
    w.u8(1);
    out.arena.set(context, w);
    Placed { state, context }
}

fn constrain(
    out: &mut Records,
    group: Ref,
    index: usize,
    constraint: &Constraint,
    placed: &[Placed],
) -> Ref {
    let sides = constraint.faces.map(|face| {
        let Placed { state, context } = placed[face.of.0];
        let plane = out.add(class::PLANE, 0x0002_0200, |w| {
            w.u32(0).u32(context.stored()).u32(0).u32(0).u32(0);
            for vector in plane(face) {
                vector.into_iter().for_each(|value| {
                    w.f64(value);
                });
            }
        });
        let side = out.arena.reserve(class::SIDE);
        let mut w = record_head(side);
        w.u32(state.stored()).u32(plane.stored()).u32(0);
        out.arena.set(side, w);
        side
    });
    let offset = out.implied(Amount::Length(0.0));
    let holder = out.arena.reserve(class::HOLDER);
    let mut w = record_head(holder);
    // the value itself, as a length
    w.u8(3).u8(0).u32(offset.stored()).u32(0);
    out.arena.set(holder, w);

    let at = out.arena.reserve(class::CONSTRAINT);
    let mut w = out.head(at, Ref::NULL, 0x0002_0000);
    w.i32(-1).u32(group.stored()).u8(match constraint.fit {
        Fit::Mate => 1,
        Fit::Flush => 2,
    });
    refs(&mut w, LIST, &sides);
    refs(&mut w, LIST, &[holder]);
    w.u8(0).u32(number(index)).u32(0).u8(3);
    out.arena.set(at, w);
    at
}

/// Origin of a face in centimetres, and two directions whose cross product looks out of the part
fn plane(face: Face) -> [[f64; 3]; 3] {
    let unit = |axis: usize| std::array::from_fn(|place| f64::from(u8::from(place == axis % 3)));
    let axis = face.axis as usize;
    let mut origin = [0.0; 3];
    origin[axis] = face.at / CM;
    let [u, v] = [unit(axis + 1), unit(axis + 2)];
    if face.outward {
        [origin, u, v]
    } else {
        [origin, v, u]
    }
}

/// A place without a turn, as a matrix that leaves out ones and zeros
pub fn matrix(w: &mut Writer, origin: [f64; 3]) {
    // the last column of the first three rows
    let explicit = (0..3)
        .filter(|row| origin[*row] != 0.0)
        .fold(0, |bits, row| bits | 1_u16 << (row * 4 + 3));
    w.u16(0x8421).u16(0x7bde & !explicit);
    for value in origin.into_iter().filter(|value| *value != 0.0) {
        w.f64(value / CM);
    }
}

/// Two plates on top of each other, with one mate and two flushes that leave no freedom
pub fn stack(plate: &crate::graph::Plate, target: Target) -> Result<Assembly> {
    let occurrence = |name: &str, z, grounded| Occurrence {
        name: name.into(),
        target: 0,
        origin: [0.0, 0.0, z],
        grounded,
    };
    let face = |of, axis, outward, at| Face {
        of: OccurrenceId(of),
        axis,
        outward,
        at,
    };
    let flush = |axis| Constraint {
        fit: Fit::Flush,
        faces: [0, 1].map(|of| face(of, axis, false, 0.0)),
    };
    let mate = Constraint {
        fit: Fit::Mate,
        faces: [
            face(0, Axis::Z, true, plate.thickness),
            face(1, Axis::Z, false, 0.0),
        ],
    };
    Assembly::new(
        vec![target],
        vec![
            occurrence("lower", 0.0, true),
            occurrence("upper", plate.thickness, false),
        ],
        vec![mate, flush(Axis::X), flush(Axis::Y)],
    )
}
