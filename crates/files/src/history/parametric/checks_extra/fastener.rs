//! Screws by their standards, with everything that has to hold around one

use feruscad_kernel::{
    self as k, Axis, Drawing, Loop, Path, Plane, PlaneName, Profile, REACH, RoundOptions,
    ShapeError, Solid, Tolerance, trig::sin_cos_degrees, v2, v3,
};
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
    /// Across the crests of the thread, in mm
    pub fn diameter(self) -> f64 {
        row(self, [2., 2.5, 3., 4., 5., 6., 8., 10.])
    }

    /// Coarse thread pitch in millimeters.
    pub fn pitch(self) -> f64 {
        row(self, [0.4, 0.45, 0.5, 0.7, 0.8, 1., 1.25, 1.5])
    }

    /// The widest diameter of a socket for a bolt after ISO 2725-1, in mm. The end with the square
    /// drive is the wider one for small heads
    pub fn socket(self) -> f64 {
        row(self, [12.5, 12.5, 12.5, 12.5, 12.5, 14.7, 18.5, 22.])
    }
}

/// What a tool grips on a head, in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeadDrive {
    /// A hexagon socket
    Socket {
        /// The least depth
        depth: f64,
    },
    /// The hexagon of a bolt
    Hexagon {
        /// The least size across its corners
        corners: f64,
    },
}

/// The sizes of a head, the largest that its standard allows, in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadSizes {
    /// The widest circle around it. A hexagon has sharp corners here
    pub diameter: f64,
    /// How high it is. A countersunk head has it inside of the length of the screw
    pub height: f64,
    /// Across the flats of the socket, or of the hexagon of a bolt
    pub flats: f64,
    /// What a tool grips
    pub drive: HeadDrive,
}

impl ScrewKind {
    /// The sizes of a head from the table of its standard. ISO 7380-1 starts at M3, and a smaller
    /// button head has the sizes of that
    pub fn head(self, size: ScrewSize) -> HeadSizes {
        // the last column is the depth of the socket, or the least size across the corners of a bolt,
        // whose diameter follows from its flats
        let [diameter, height, flats, last] = match self {
            Self::SocketHeadCap => row(
                size,
                [
                    [3.8, 2., 1.5, 1.],
                    [4.5, 2.5, 2., 1.1],
                    [5.5, 3., 2.5, 1.3],
                    [7., 4., 3., 2.],
                    [8.5, 5., 4., 2.5],
                    [10., 6., 5., 3.],
                    [13., 8., 6., 4.],
                    [16., 10., 8., 5.],
                ],
            ),
            Self::ButtonHead => row(
                size,
                [
                    [5.7, 1.65, 2., 1.04],
                    [5.7, 1.65, 2., 1.04],
                    [5.7, 1.65, 2., 1.04],
                    [7.6, 2.2, 2.5, 1.3],
                    [9.5, 2.75, 3., 1.56],
                    [10.5, 3.3, 4., 2.08],
                    [14., 4.4, 5., 2.6],
                    [17.5, 5.5, 6., 3.12],
                ],
            ),
            Self::Countersunk => row(
                size,
                [
                    [4.7, 1.35, 1.3, 0.75],
                    [5.88, 1.69, 1.5, 1.],
                    [6.72, 1.86, 2., 1.1],
                    [8.96, 2.48, 2.5, 1.4],
                    [11.2, 3.1, 3., 1.75],
                    [13.44, 3.72, 4., 2.2],
                    [17.92, 4.96, 5., 2.9],
                    [22.4, 6.2, 6., 3.5],
                ],
            ),
            Self::HexBolt => row(
                size,
                [
                    [0., 1.525, 4., 4.32],
                    [0., 1.825, 5., 5.45],
                    [0., 2.125, 5.5, 6.01],
                    [0., 2.925, 7., 7.66],
                    [0., 3.65, 8., 8.79],
                    [0., 4.15, 10., 11.05],
                    [0., 5.45, 13., 14.38],
                    [0., 6.58, 16., 17.77],
                ],
            ),
        };
        let (diameter, drive) = match self {
            Self::HexBolt => (corners(flats), HeadDrive::Hexagon { corners: last }),
            Self::SocketHeadCap | Self::ButtonHead | Self::Countersunk => {
                (diameter, HeadDrive::Socket { depth: last })
            }
        };
        HeadSizes {
            diameter,
            height,
            flats,
            drive,
        }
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
        let misfit = if self.stack.is_empty() {
            Some("a screw needs a part under its head")
        } else {
            self.misfit()
        };
        misfit.map_or(Ok(()), |why| {
            Err(ModelError::InvalidShape {
                feature: by.clone(),
                why,
            })
        })
    }

    /// Why no such screw goes with its hold and its tool, whatever the sizes are
    fn misfit(&self) -> Option<&'static str> {
        let screw = &self.screw;
        let is_bolt = screw.kind == ScrewKind::HexBolt;
        let why = if screw.kind == ScrewKind::ButtonHead && screw.size < ScrewSize::M3 {
            "ISO 7380-1 starts at M3"
        } else if matches!(self.hold, ScrewHold::Insert { .. }) && screw.size > ScrewSize::M8 {
            NO_INSERT
        } else if is_bolt && matches!(self.rules.tool, Some(ScrewTool::HexKey)) {
            "the head of a bolt has no socket for a hex key"
        } else if !is_bolt && matches!(self.rules.tool, Some(ScrewTool::Socket)) {
            "a socket turns only the head of a hex bolt"
        } else {
            return None;
        };
        Some(why)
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

/// A material that a screw cuts or finds its thread in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stock {
    Plastic,
    Metal,
    Wood,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Hold {
    Cut(Stock),
    Anchor { hole: f64, depth: f64 },
    Insert { insert: Insert, grip: f64 },
    Nut { nut: Nut, grip: f64 },
}

/// A screw in its place with the sizes and limits of now, in mm
#[derive(Clone, Copy, Debug)]
pub struct SizedScrew {
    kind: ScrewKind,
    size: ScrewSize,
    pub(super) head: HeadSizes,
    pub(super) length: f64,
    pub(super) thread: f64,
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

/// Why there is no insert for the largest screw
const NO_INSERT: &str = "the table of heat-set inserts ends at M8";

/// Between two opposite corners of a hexagon
pub(super) fn corners(flats: f64) -> f64 {
    flats * (1. / sin_cos_degrees(30.).1)
}

impl SizedScrew {
    /// The screw of an installation with its limits, wherever that is and whatever parts it names
    pub fn of(own: &PlannedInstall, parameters: &Parameters) -> Result<Self, String> {
        if let Some(why) = own.misfit() {
            return Err(why.into());
        }
        for size in own.sizes().into_iter().filter(|size| size.positive) {
            let value = parameters
                .as_kind(size.formula, size.dimension)
                .map_err(text)?;
            if value <= 0. {
                return Err(format!(
                    "the {} of the screw has to be above 0 mm, and it is {value} mm",
                    size.label
                ));
            }
        }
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
        let head = screw.kind.head(size);
        let (diameter, pitch) = (size.diameter(), size.pitch());
        let length = mm(&screw.length)?;
        let neck = match screw.kind {
            ScrewKind::Countersunk => head.height,
            ScrewKind::SocketHeadCap | ScrewKind::ButtonHead | ScrewKind::HexBolt => 0.,
        };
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
            ScrewHold::Plastic => Hold::Cut(Stock::Plastic),
            ScrewHold::Metal => Hold::Cut(Stock::Metal),
            ScrewHold::Wood => Hold::Cut(Stock::Wood),
            ScrewHold::Anchor { hole, depth } => {
                let (hole, depth) = (mm(hole)?, mm(depth)?);
                if hole < diameter {
                    return Err("the anchor hole is narrower than the screw".into());
                }
                Hold::Anchor { hole, depth }
            }
            ScrewHold::Insert { grip } => {
                let rows = [
                    [3.6, 4., 3.2, 1.3],
                    [4.6, 5.7, 4., 1.6],
                    [4.6, 5.7, 4., 1.6],
                    [6.3, 8.1, 5.6, 2.1],
                    [7.1, 9.5, 6.4, 2.6],
                    [8.7, 12.7, 8., 3.3],
                    [10.1, 12.7, 9.6, 4.5],
                ];
                let &[diameter, length, hole, wall] = rows.get(size as usize).ok_or(NO_INSERT)?;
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
            kind: screw.kind,
            size,
            head,
            length,
            thread,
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

    pub(super) fn is_cone(&self) -> bool {
        self.kind == ScrewKind::Countersunk
    }

    fn is_bolt(&self) -> bool {
        self.kind == ScrewKind::HexBolt
    }

    /// The radius of the thread
    pub(super) fn radius(&self) -> f64 {
        self.size.diameter() / 2.
    }

    pub(super) fn pitch(&self) -> f64 {
        self.size.pitch()
    }

    /// How far its shank starts below where it is measured from
    pub(super) fn head_depth(&self) -> f64 {
        if self.is_cone() { self.head.height } else { 0. }
    }

    /// How far its head stands above where it is measured from
    pub(super) fn head_top(&self) -> f64 {
        if self.is_cone() { 0. } else { self.head.height }
    }

    /// The diameter of a recess that leaves no gap, which is that of the socket around a bolt
    pub(super) fn recess(&self) -> f64 {
        if self.is_bolt() {
            self.head.diameter.max(self.size.socket())
        } else {
            self.head.diameter
        }
    }

    pub(super) fn tool_diameter(&self) -> f64 {
        self.tool.unwrap_or(if self.is_bolt() {
            self.size.socket()
        } else {
            corners(self.head.flats)
        })
    }

    /// The room for its tool, from the head to the end of the free way above it
    pub(super) fn tool_room(&self) -> Result<Solid, ShapeError> {
        let top = self.head_top();
        // a socket goes around the head
        let foot = if self.is_bolt() && self.tool.is_none() {
            0.
        } else {
            top
        } + LIFT;
        let options = RoundOptions {
            at: v3(0., 0., foot),
            ..RoundOptions::default()
        };
        k::cylinder(
            self.tool_diameter() * 0.5,
            top + self.access - foot,
            options,
        )
    }

    /// The modeled smooth shank and head. Compare these with the actual placed
    /// part on every rebuild, before granting any thread allowance.
    pub(super) fn solid(&self) -> Result<Solid, ShapeError> {
        let HeadSizes {
            diameter,
            height: h,
            flats,
            drive,
        } = self.head;
        let hex = |from, to| {
            let face = Plane::named(PlaneName::Xy, from)?;
            Drawing::from(Profile::new(Loop::regular(flats, 6)?)?)
                .on(face)
                .extrude(to - from, Tolerance::STANDARD)
        };
        let (r, w) = (self.radius(), diameter / 2.);
        let mut path = Path::start(v2(0., -self.length))?;
        path.line_to(v2(r, -self.length))?;
        match self.kind {
            ScrewKind::SocketHeadCap => path
                .line_to(v2(r, 0.))?
                .line_to(v2(w, 0.))?
                .line_to(v2(w, h))?
                .line_to(v2(0., h))?,
            ScrewKind::Countersunk => path
                .line_to(v2(r, r - w))?
                .line_to(v2(w, 0.))?
                .line_to(v2(0., 0.))?,
            ScrewKind::ButtonHead => {
                let ball = (w * w + h * h) / (2. * h);
                let mid = w / 2.;
                let rise = (ball * ball - mid * mid).sqrt() - (ball - h);
                path.line_to(v2(r, 0.))?
                    .line_to(v2(w, 0.))?
                    .arc_through(v2(mid, rise), v2(0., h))?
            }
            ScrewKind::HexBolt => path.line_to(v2(r, h / 2.))?.line_to(v2(0., h / 2.))?,
        };
        let face = Plane::named(PlaneName::Xz, 0.)?;
        let rod = Drawing::from(Profile::new(path.close()?)?)
            .on(face)
            .revolve(Axis::default(), 360., Tolerance::STANDARD)?;
        match drive {
            HeadDrive::Hexagon { .. } => hex(0., h)?.union(&rod),
            HeadDrive::Socket { depth } => {
                let top = self.head_top();
                rod.cut(&hex(top - depth, top + 1.)?)
            }
        }
    }
}
