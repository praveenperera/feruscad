//! Screws by their standards, with everything that has to hold around one

use feruscad_kernel::{REACH, trig::sin_cos_degrees};
use feruscad_units::Dimension;

use super::super::{Formula, Key, ModelError, Parameters, PlannedDirection, Sized};
use super::text;

/// The standard of a screw
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrewKind {
    /// ISO 4762
    SocketHeadCap,
    /// ISO 7380-1, from M3 on
    ButtonHead,
    /// ISO 10642
    Countersunk,
    /// ISO 4014
    HexBolt,
}

/// A metric size with a coarse thread
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScrewSize {
    /// 2 mm
    M2,
    /// 2.5 mm
    M2_5,
    /// 3 mm
    M3,
    /// 4 mm
    M4,
    /// 5 mm
    M5,
    /// 6 mm
    M6,
    /// 8 mm
    M8,
    /// 10 mm
    M10,
}

/// A row for each [`ScrewSize`]
fn row<T: Copy>(size: ScrewSize, rows: [T; 8]) -> T {
    rows[size as usize]
}

impl ScrewSize {
    fn diameter(self) -> f64 {
        row(self, [2., 2.5, 3., 4., 5., 6., 8., 10.])
    }

    /// Coarse thread pitch in millimeters.
    pub fn pitch(self) -> f64 {
        row(self, [0.4, 0.45, 0.5, 0.7, 0.8, 1., 1.25, 1.5])
    }
}

/// How much of a shank has a thread
#[derive(Clone, Debug, PartialEq)]
pub enum ScrewThread {
    /// As the standards have it: two diameters and 12 mm, or the whole of a shorter shank
    Usual,
    /// The whole shank
    Whole,
    /// So much from the tip on
    Length(Formula),
}

/// A screw or a bolt
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedScrew {
    /// Its standard
    pub kind: ScrewKind,
    /// Its thread
    pub size: ScrewSize,
    /// Without the head, but with a countersunk one
    pub length: Formula,
    /// How much of it has a thread
    pub thread: ScrewThread,
}

/// What the thread of the screw holds on to in the last part. An insert and a nut have the size of the
/// screw
#[derive(Clone, Debug, PartialEq)]
pub enum ScrewHold {
    /// The part itself, which is soft
    Plastic,
    /// The part itself, which is hard
    Metal,
    /// A pilot hole in wood
    Wood,
    /// An anchor at the entry face of the last part
    Anchor {
        /// Diameter of the plain bore
        hole: Formula,
        /// Required embedment
        depth: Formula,
    },
    /// A heat-set insert
    Insert {
        /// From where the screw is measured to the top of the insert
        grip: Formula,
    },
    /// A hex nut
    Nut {
        /// From where the screw is measured to the face of the nut that it reaches first
        grip: Formula,
    },
}

/// What turns a screw
#[derive(Clone, Debug, PartialEq)]
pub enum ScrewTool {
    /// For heads with a socket
    HexKey,
    /// For the head of a bolt
    Socket,
    /// Anything of this diameter
    Round(Formula),
}

/// Limits that a design may set itself. Without one, the usual limit holds
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScrewRules {
    /// The least thread that holds
    pub thread: Option<Formula>,
    /// The least material around the screw
    pub wall: Option<Formula>,
    /// The least room at the tip
    pub tip_room: Option<Formula>,
    /// The tool
    pub tool: Option<ScrewTool>,
    /// The free way above the head
    pub access: Option<Formula>,
    /// Whether the head may stand out of its recess
    pub may_stand_out: bool,
}

/// A screw in its place, with the parts around it
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedInstall {
    /// The screw
    pub screw: PlannedScrew,
    /// Where it is measured from
    pub at: [Formula; 3],
    /// The way that it goes
    pub into: PlannedDirection,
    /// The part under its head, those that it goes through, and the one that holds its thread. One
    /// part may be all of them
    pub stack: Vec<Key>,
    /// All others that are there while the screw goes in
    pub around: Vec<Key>,
    /// What holds the thread
    pub hold: ScrewHold,
    /// The limits
    pub rules: ScrewRules,
}

impl PlannedInstall {
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        Self::sizes_of(
            &self.screw,
            &self.at,
            &self.into,
            Some(&self.hold),
            &self.rules,
        )
    }

    pub(super) fn sizes_of<'a>(
        screw: &'a PlannedScrew,
        at: &'a [Formula; 3],
        into: &'a PlannedDirection,
        hold: Option<&'a ScrewHold>,
        rules: &'a ScrewRules,
    ) -> Vec<Sized<'a>> {
        let ScrewRules {
            thread,
            wall,
            tip_room,
            tool,
            access,
            may_stand_out: _,
        } = rules;
        let mut all = vec![Sized::positive("length", &screw.length)];
        if let ScrewThread::Length(own) = &screw.thread {
            all.push(Sized::positive("thread", own));
        }
        all.extend(at.iter().map(|own| Sized::length("place", own)));
        all.extend(into.sizes());
        match hold {
            Some(ScrewHold::Insert { grip } | ScrewHold::Nut { grip }) => {
                all.push(Sized::length("grip", grip));
            }
            Some(ScrewHold::Anchor { hole, depth }) => {
                all.push(Sized::positive("anchor hole", hole));
                all.push(Sized::positive("anchor depth", depth));
            }
            Some(ScrewHold::Plastic | ScrewHold::Metal | ScrewHold::Wood) | None => {}
        }
        let limits = [
            ("least thread", thread),
            ("least wall", wall),
            ("least tip room", tip_room),
            ("access", access),
        ];
        for (label, own) in limits {
            all.extend(own.as_ref().map(|own| Sized::positive(label, own)));
        }
        if let Some(ScrewTool::Round(own)) = tool {
            all.push(Sized::positive("tool", own));
        }
        all
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        Self::formulas_mut_of(
            &mut self.screw,
            &mut self.at,
            &mut self.into,
            Some(&mut self.hold),
            &mut self.rules,
        )
    }

    pub(super) fn formulas_mut_of<'a>(
        screw: &'a mut PlannedScrew,
        at: &'a mut [Formula; 3],
        into: &'a mut PlannedDirection,
        hold: Option<&'a mut ScrewHold>,
        rules: &'a mut ScrewRules,
    ) -> Vec<&'a mut Formula> {
        let mut all = vec![&mut screw.length];
        if let ScrewThread::Length(own) = &mut screw.thread {
            all.push(own);
        }
        all.extend(at);
        all.extend(into.formulas_mut());
        match hold {
            Some(ScrewHold::Insert { grip } | ScrewHold::Nut { grip }) => all.push(grip),
            Some(ScrewHold::Anchor { hole, depth }) => all.extend([hole, depth]),
            Some(ScrewHold::Plastic | ScrewHold::Metal | ScrewHold::Wood) | None => {}
        }
        let limits = [
            &mut rules.thread,
            &mut rules.wall,
            &mut rules.tip_room,
            &mut rules.access,
        ];
        all.extend(limits.into_iter().flatten());
        if let Some(ScrewTool::Round(own)) = &mut rules.tool {
            all.push(own);
        }
        all
    }

    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        let screw = &self.screw;
        let is_bolt = screw.kind == ScrewKind::HexBolt;
        let why = if self.stack.is_empty() {
            "a screw needs a part under its head"
        } else if screw.kind == ScrewKind::ButtonHead && screw.size < ScrewSize::M3 {
            "ISO 7380-1 starts at M3"
        } else if matches!(self.hold, ScrewHold::Insert { .. }) && screw.size > ScrewSize::M8 {
            "the table of heat-set inserts ends at M8"
        } else if is_bolt && matches!(self.rules.tool, Some(ScrewTool::HexKey)) {
            "the head of a bolt has no socket for a hex key"
        } else if !is_bolt && matches!(self.rules.tool, Some(ScrewTool::Socket)) {
            "a socket turns only the head of a hex bolt"
        } else {
            return Ok(());
        };
        Err(ModelError::InvalidShape {
            feature: by.clone(),
            why,
        })
    }
}

/// A heat-set insert by the table of its standard, in mm
#[derive(Clone, Copy, Debug)]
pub(super) struct Insert {
    pub(super) diameter: f64,
    pub(super) length: f64,
    pub(super) hole: f64,
    pub(super) wall: f64,
}

/// A hex nut by the table of its standard, in mm
#[derive(Clone, Copy, Debug)]
pub(super) struct Nut {
    pub(super) flats: f64,
    pub(super) height: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Hold {
    Plastic,
    Metal,
    Wood,
    Anchor { hole: f64, depth: f64 },
    Insert { insert: Insert, grip: f64 },
    Nut { nut: Nut, grip: f64 },
}

/// A screw with the sizes of now, in mm
#[derive(Clone, Copy, Debug)]
pub(super) struct Screw {
    pub(super) is_cone: bool,
    is_bolt: bool,
    pub(super) diameter: f64,
    pub(super) pitch: f64,
    pub(super) length: f64,
    pub(super) thread: f64,
    pub(super) head: f64,
    height: f64,
    flats: f64,
    socket: f64,
    pub(super) hold: Hold,
    pub(super) least_thread: Option<f64>,
    pub(super) least_wall: Option<f64>,
    pub(super) tip_room: Option<f64>,
    tool: Option<f64>,
    pub(super) access: f64,
    pub(super) may_stand_out: bool,
}

/// The room for a tool starts this far above the head, so that the two do not touch
const LIFT: f64 = 0.05;

/// The free way above a head that a design does not tell
const ACCESS: f64 = 40.;

/// Between two opposite corners of a hexagon
pub(super) fn corners(flats: f64) -> f64 {
    flats * (1. / sin_cos_degrees(30.).1)
}

impl Screw {
    pub(super) fn of(own: &PlannedInstall, parameters: &Parameters) -> Result<Self, String> {
        let mm = |own: &Formula| {
            let length = parameters.as_kind(own, Dimension::LENGTH).map_err(text)?;
            if length.abs() <= REACH {
                Ok(length)
            } else {
                Err(format!("{length} mm is out of reach"))
            }
        };
        let some = |own: &Option<Formula>| own.as_ref().map(mm).transpose();
        let (screw, size) = (&own.screw, own.screw.size);
        // the diameter and the height of a head, and the way across its flats or those of its socket
        let [head, height, flats] = match screw.kind {
            ScrewKind::SocketHeadCap => row(
                size,
                [
                    [3.8, 2., 1.5],
                    [4.5, 2.5, 2.],
                    [5.5, 3., 2.5],
                    [7., 4., 3.],
                    [8.5, 5., 4.],
                    [10., 6., 5.],
                    [13., 8., 6.],
                    [16., 10., 8.],
                ],
            ),
            ScrewKind::ButtonHead => row(
                size,
                [
                    [5.7, 1.65, 2.],
                    [5.7, 1.65, 2.],
                    [5.7, 1.65, 2.],
                    [7.6, 2.2, 2.5],
                    [9.5, 2.75, 3.],
                    [10.5, 3.3, 4.],
                    [14., 4.4, 5.],
                    [17.5, 5.5, 6.],
                ],
            ),
            ScrewKind::Countersunk => row(
                size,
                [
                    [4.7, 1.35, 1.3],
                    [5.88, 1.69, 1.5],
                    [6.72, 1.86, 2.],
                    [8.96, 2.48, 2.5],
                    [11.2, 3.1, 3.],
                    [13.44, 3.72, 4.],
                    [17.92, 4.96, 5.],
                    [22.4, 6.2, 6.],
                ],
            ),
            ScrewKind::HexBolt => {
                let [height, flats] = row(
                    size,
                    [
                        [1.525, 4.],
                        [1.825, 5.],
                        [2.125, 5.5],
                        [2.925, 7.],
                        [3.65, 8.],
                        [4.15, 10.],
                        [5.45, 13.],
                        [6.58, 16.],
                    ],
                );
                [corners(flats), height, flats]
            }
        };
        let (diameter, pitch) = (size.diameter(), size.pitch());
        let is_cone = screw.kind == ScrewKind::Countersunk;
        let length = mm(&screw.length)?;
        let neck = if is_cone { height } else { 0. };
        let shank = length - neck;
        if shank <= pitch {
            return Err("nothing is left of the thread of the screw below its head".into());
        }
        let thread = match &screw.thread {
            ScrewThread::Usual => shank.min(diameter * 2. + 12.),
            ScrewThread::Whole => shank,
            ScrewThread::Length(own) => mm(own)?,
        };
        if thread > shank {
            return Err(format!(
                "the thread of {thread} mm is longer than the shank of {shank} mm"
            ));
        }
        let on_shank = |grip: &Formula| {
            let grip = mm(grip)?;
            if (neck..length).contains(&grip) {
                Ok(grip)
            } else {
                Err(format!(
                    "what holds the thread lies {grip} mm below where the screw is measured from, and not around its shank"
                ))
            }
        };
        let hold = match &own.hold {
            ScrewHold::Plastic => Hold::Plastic,
            ScrewHold::Metal => Hold::Metal,
            ScrewHold::Wood => Hold::Wood,
            ScrewHold::Anchor { hole, depth } => {
                let (hole, depth) = (mm(hole)?, mm(depth)?);
                if hole < diameter {
                    return Err("the anchor hole is narrower than the screw".into());
                }
                if depth <= 0. {
                    return Err("the anchor depth must be positive".into());
                }
                Hold::Anchor { hole, depth }
            }
            ScrewHold::Insert { grip } => {
                let [diameter, length, hole, wall] = row(
                    size,
                    [
                        [3.6, 4., 3.2, 1.3],
                        [4.6, 5.7, 4., 1.6],
                        [4.6, 5.7, 4., 1.6],
                        [6.3, 8.1, 5.6, 2.1],
                        [7.1, 9.5, 6.4, 2.6],
                        [8.7, 12.7, 8., 3.3],
                        [10.1, 12.7, 9.6, 4.5],
                        [f64::NAN; 4],
                    ],
                );
                Hold::Insert {
                    insert: Insert {
                        diameter,
                        length,
                        hole,
                        wall,
                    },
                    grip: on_shank(grip)?,
                }
            }
            ScrewHold::Nut { grip } => {
                let [flats, height] = row(
                    size,
                    [
                        [4., 1.6],
                        [5., 2.],
                        [5.5, 2.4],
                        [7., 3.2],
                        [8., 4.7],
                        [10., 5.2],
                        [13., 6.8],
                        [16., 8.4],
                    ],
                );
                Hold::Nut {
                    nut: Nut { flats, height },
                    grip: on_shank(grip)?,
                }
            }
        };
        let access = some(&own.rules.access)?.unwrap_or(ACCESS);
        if access <= LIFT {
            return Err(format!(
                "room for the tool starts {LIFT} mm above the head, and it ends after {access} mm"
            ));
        }
        Ok(Self {
            is_cone,
            is_bolt: screw.kind == ScrewKind::HexBolt,
            diameter,
            pitch,
            length,
            thread,
            head,
            height,
            flats,
            socket: row(size, [12.5, 12.5, 12.5, 12.5, 12.5, 14.7, 18.5, 22.]),
            hold,
            least_thread: some(&own.rules.thread)?,
            least_wall: some(&own.rules.wall)?,
            tip_room: some(&own.rules.tip_room)?,
            tool: match &own.rules.tool {
                Some(ScrewTool::Round(own)) => Some(mm(own)?),
                Some(ScrewTool::HexKey | ScrewTool::Socket) | None => None,
            },
            access,
            may_stand_out: own.rules.may_stand_out,
        })
    }

    /// How far its shank starts below where it is measured from
    pub(super) fn head_depth(&self) -> f64 {
        if self.is_cone { self.height } else { 0. }
    }

    /// How far its head stands above where it is measured from
    pub(super) fn head_top(&self) -> f64 {
        if self.is_cone { 0. } else { self.height }
    }

    /// The diameter of a recess that leaves no gap, which is that of the socket around a bolt
    pub(super) fn recess(&self) -> f64 {
        if self.is_bolt {
            self.head.max(self.socket)
        } else {
            self.head
        }
    }

    pub(super) fn tool_diameter(&self) -> f64 {
        self.tool.unwrap_or(if self.is_bolt {
            self.socket
        } else {
            corners(self.flats)
        })
    }

    /// Where the room for the tool starts and ends, above where the screw is measured from
    pub(super) fn tool_room(&self) -> [f64; 2] {
        let top = self.head_top();
        // a socket goes around the head
        let foot = if self.is_bolt && self.tool.is_none() {
            0.
        } else {
            top
        };
        [foot + LIFT, top + self.access]
    }
}

impl Screw {
    /// The modeled smooth shank and head. Compare these with the actual placed
    /// part on every rebuild, before granting any thread allowance.
    pub(super) fn solid(
        &self,
        plan: &PlannedScrew,
    ) -> Result<feruscad_kernel::Solid, feruscad_kernel::ShapeError> {
        use feruscad_kernel::{
            Axis, Drawing, Loop, Path, Plane, PlaneName, Profile, Tolerance, v2,
        };
        let hex = |from, to| {
            let face = Plane::named(PlaneName::Xy, from)?;
            Drawing::from(Profile::new(Loop::regular(self.flats, 6)?)?)
                .on(face)
                .extrude(to - from, Tolerance::STANDARD)
        };
        let (r, w, h) = (self.diameter / 2., self.head / 2., self.height);
        let mut path = Path::start(v2(0., -self.length))?;
        path.line_to(v2(r, -self.length))?;
        let depth = match plan.kind {
            ScrewKind::SocketHeadCap => {
                path.line_to(v2(r, 0.))?
                    .line_to(v2(w, 0.))?
                    .line_to(v2(w, h))?
                    .line_to(v2(0., h))?;
                row(plan.size, [1., 1.1, 1.3, 2., 2.5, 3., 4., 5.])
            }
            ScrewKind::Countersunk => {
                path.line_to(v2(r, r - w))?
                    .line_to(v2(w, 0.))?
                    .line_to(v2(0., 0.))?;
                row(plan.size, [0.75, 1., 1.1, 1.4, 1.75, 2.2, 2.9, 3.5])
            }
            ScrewKind::ButtonHead => {
                let ball = (w * w + h * h) / (2. * h);
                let mid = w / 2.;
                let rise = (ball * ball - mid * mid).sqrt() - (ball - h);
                path.line_to(v2(r, 0.))?
                    .line_to(v2(w, 0.))?
                    .arc_through(v2(mid, rise), v2(0., h))?;
                row(plan.size, [1.04, 1.04, 1.04, 1.3, 1.56, 2.08, 2.6, 3.12])
            }
            ScrewKind::HexBolt => {
                path.line_to(v2(r, h / 2.))?.line_to(v2(0., h / 2.))?;
                0.
            }
        };
        let face = Plane::named(PlaneName::Xz, 0.)?;
        let rod = Drawing::from(Profile::new(path.close()?)?)
            .on(face)
            .revolve(Axis::default(), 360., Tolerance::STANDARD)?;
        if self.is_bolt {
            return hex(0., h)?.union(&rod);
        }
        let top = self.head_top();
        rod.cut(&hex(top - depth, top + 1.)?)
    }
}
