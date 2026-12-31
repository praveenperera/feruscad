//! Stepped tool envelopes in fastener coordinates, with +Z pointing out of the head.
//!
//! These solids describe space alone. They establish neither torque capacity nor
//! clearance for a hand. Presets combine catalog or nominal dimensions with synthetic sections. Contact
//! with an outer envelope alone does not establish contact with a real tool.

use crate::{
    Direction, DriveTool, Fastener, Fault, FaultCode, Length, Loop, Plane, Point2, Point3, Result,
    Solid, degrees, mm,
};

/// Where the envelope dimensions came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DimensionalSource {
    /// Standard and edition describing the outer dimensions.
    Standard(String),
    /// Caller-supplied measurements identifying the tool or measurement record.
    Measured(String),
    /// Caller-supplied per-size upper bounds with their supporting source.
    ConservativeEstimate(String),
    /// Simplified model without established bounds for the complete tool.
    Synthetic(String),
}

/// The mating feature, independent of the shape reserved for the tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecessKind {
    /// Internal hexagon.
    HexSocket,
    /// Cross recess.
    Phillips,
    /// Six-lobed recess.
    Torx,
    /// External hexagon surrounded by a socket.
    HexBolt,
}

/// Which arm of an L-key goes into the socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngagedArm {
    /// Short reach with the long arm sweeping.
    Short,
    /// Long reach with the short arm sweeping.
    Long,
}

/// Cross driver designation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhillipsSize {
    /// PH0.
    Ph0,
    /// PH1.
    Ph1,
    /// PH2.
    Ph2,
}

/// Six-lobed driver designation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TorxSize {
    /// T10.
    T10,
    /// T15.
    T15,
    /// T20.
    T20,
    /// T25.
    T25,
}

/// One cylindrical portion of a tool, measured along its axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolSegment {
    diameter: Length,
    length: Length,
}

fn positive(value: Length, name: &str) -> Result<()> {
    if value > Length::ZERO && value.is_finite() {
        Ok(())
    } else {
        Err(Fault::new(
            FaultCode::OutOfRange,
            name,
            "expected a finite positive length",
        ))
    }
}

// A radial or axial edge of the revolved polygon must exceed this length.
const MIN_EDGE: f64 = 1e-9;

impl ToolSegment {
    /// Radius and length must both exceed the kernel minimum edge of 1e-9 mm.
    pub fn new(diameter: Length, length: Length) -> Result<Self> {
        positive(diameter, "tool diameter")?;
        positive(length, "tool length")?;
        if diameter * 0.5 <= mm(MIN_EDGE) || length <= mm(MIN_EDGE) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "tool segment",
                "radius and length must exceed 1e-9 mm",
            ));
        }
        Ok(Self { diameter, length })
    }

    /// Outside diameter.
    pub fn diameter(self) -> Length {
        self.diameter
    }

    /// Extent along +Z.
    pub fn length(self) -> Length {
        self.length
    }
}

/// Space occupied beyond the shaft and optional collar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolOuter {
    /// Grip or ratchet head.
    Cylinder(ToolSegment),
    /// Full turn of the free arm about the inserted arm.
    LKey {
        /// Arm inserted in the recess.
        engaged: EngagedArm,
        /// Disk including the outside edge of the free arm.
        sweep: ToolSegment,
    },
}

/// Coaxial space occupied by a fully engaged tool, starting at the end of its tip.
///
/// The engagement datum is Z = 0. The head face is at the engagement depth.
/// To place the solid relative to that face, shift it down by the depth once.
/// Exclude the driven fastener itself from obstacles. An envelope models neither
/// torque capacity nor room for a hand.
#[derive(Clone, Debug)]
pub struct ToolEnvelope {
    profile: Profile,
    solid: Solid,
}

#[derive(Clone, Debug, PartialEq)]
struct Profile {
    recess: RecessKind,
    engagement_depth: Length,
    source: DimensionalSource,
    tip: ToolSegment,
    shaft: ToolSegment,
    collar: Option<ToolSegment>,
    outer: ToolOuter,
}

impl PartialEq for ToolEnvelope {
    fn eq(&self, other: &Self) -> bool {
        self.profile == other.profile
    }
}

impl ToolEnvelope {
    /// Records measured or specified dimensions in order from the engagement datum.
    /// The engaged portion must fit within the tip. The source identifies the
    /// caller's evidence and is not independently checked. Built-in profiles
    /// use [DimensionalSource::Synthetic] for their assumed outer dimensions.
    pub fn new(
        recess: RecessKind,
        engagement_depth: Length,
        source: DimensionalSource,
        tip: ToolSegment,
        shaft: ToolSegment,
        collar: Option<ToolSegment>,
        outer: ToolOuter,
    ) -> Result<Self> {
        positive(engagement_depth, "engagement depth")?;
        if engagement_depth > tip.length {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "engagement depth",
                "the tip is too short",
            ));
        }
        let (DimensionalSource::Standard(note)
        | DimensionalSource::Measured(note)
        | DimensionalSource::Synthetic(note)
        | DimensionalSource::ConservativeEstimate(note)) = &source;
        if note.trim().is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "tool dimensions",
                "name their source",
            ));
        }
        if matches!(outer, ToolOuter::LKey { .. }) && recess != RecessKind::HexSocket {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "L-key",
                "expected a hex socket",
            ));
        }
        let profile = Profile {
            recess,
            engagement_depth,
            source,
            tip,
            shaft,
            collar,
            outer,
        };
        let solid = revolve(profile.segments())?;
        Ok(Self { profile, solid })
    }

    /// Mating feature.
    pub fn recess(&self) -> RecessKind {
        self.profile.recess
    }

    /// Distance from the end of the tip to the head face.
    pub fn engagement_depth(&self) -> Length {
        self.profile.engagement_depth
    }

    /// Provenance for the entire profile.
    pub fn source(&self) -> &DimensionalSource {
        &self.profile.source
    }

    /// Bit or outside of the socket.
    pub fn tip(&self) -> ToolSegment {
        self.profile.tip
    }

    /// Shaft, engaged key arm beyond the tip, or extension.
    pub fn shaft(&self) -> ToolSegment {
        self.profile.shaft
    }

    /// Optional transition from shaft to handle.
    pub fn collar(&self) -> Option<ToolSegment> {
        self.profile.collar
    }

    /// Typed outer section.
    pub fn outer(&self) -> ToolOuter {
        self.profile.outer
    }

    /// Grip, free arm sweep, or ratchet head.
    pub fn handle(&self) -> ToolSegment {
        self.profile.handle()
    }

    /// The arm inserted into the recess for an L-key.
    pub fn engaged_arm(&self) -> Option<EngagedArm> {
        match self.outer() {
            ToolOuter::LKey { engaged, .. } => Some(engaged),
            ToolOuter::Cylinder(_) => None,
        }
    }

    /// Outside radius of the full circle reserved for an L-key's free arm.
    pub fn sweep_radius(&self) -> Option<Length> {
        match self.outer() {
            ToolOuter::LKey { sweep, .. } => Some(sweep.diameter * 0.5),
            ToolOuter::Cylinder(_) => None,
        }
    }

    /// All occupied sections in order from the engagement datum outward.
    pub fn segments(&self) -> impl Iterator<Item = ToolSegment> {
        self.profile.segments()
    }

    /// The stepped revolution validated at construction, with SDK faceting tolerance.
    pub fn solid(&self) -> &Solid {
        &self.solid
    }

    fn driver(
        recess: RecessKind,
        name: String,
        bit: Length,
        shaft: Length,
        depth: Length,
    ) -> Result<Self> {
        Self::new(
            recess,
            depth,
            DimensionalSource::Synthetic(format!("{name} driver with assumed grip and collar")),
            ToolSegment::new(bit, mm(5.0).max(depth))?,
            ToolSegment::new(shaft, mm(35.0))?,
            Some(ToolSegment::new(mm(9.0).max(shaft), mm(4.0))?),
            ToolOuter::Cylinder(ToolSegment::new(mm(18.0), mm(62.0))?),
        )
    }

    /// Hex driver for a catalog screw, engaged to its minimum socket depth.
    pub fn precision_hex_driver(screw: Fastener) -> Result<Self> {
        let (bit, depth) = hex_dimensions(screw)?;
        Self::driver(
            RecessKind::HexSocket,
            format!("{} hex", screw.head().across_flats),
            bit,
            bit.max(mm(4.0)),
            depth,
        )
    }

    /// Cross driver with caller-specified engagement depth.
    pub fn phillips_driver(size: PhillipsSize, depth: Length) -> Result<Self> {
        let (bit, shaft) = match size {
            PhillipsSize::Ph0 => (2.5, 3.0),
            PhillipsSize::Ph1 => (3.5, 4.0),
            PhillipsSize::Ph2 => (5.5, 6.0),
        };
        Self::driver(
            RecessKind::Phillips,
            format!("{size:?}"),
            mm(bit),
            mm(shaft),
            depth,
        )
    }

    /// Six-lobed driver with caller-specified engagement depth.
    pub fn torx_driver(size: TorxSize, depth: Length) -> Result<Self> {
        let (bit, shaft) = match size {
            TorxSize::T10 => (2.8, 4.0),
            TorxSize::T15 => (3.4, 4.0),
            TorxSize::T20 => (4.0, 5.0),
            TorxSize::T25 => (4.6, 5.0),
        };
        Self::driver(
            RecessKind::Torx,
            format!("{size:?}"),
            mm(bit),
            mm(shaft),
            depth,
        )
    }

    /// Short-series L-key for a catalog screw. The sweep disk ends at the
    /// outside of the bend, measured from the inserted tip.
    pub fn hex_l_key(screw: Fastener, engaged: EngagedArm) -> Result<Self> {
        let (diameter, depth) = hex_dimensions(screw)?;
        let flats = screw.head().across_flats;
        // Short/long overall bounds in mm, using the outside-of-bend
        // datum of ISO 2936:2014 Figure 1 for both arms.
        let (short, long) = match flats.in_mm() {
            1.3 => (13., 41.),
            1.5 => (15.5, 46.5),
            2.0 => (18., 52.),
            2.5 => (20.5, 58.5),
            3.0 => (23., 66.),
            4.0 => (29., 74.),
            5.0 => (33., 85.),
            6.0 => (38., 96.),
            8.0 => (44., 108.),
            10.0 => (50., 122.),
            _ => {
                return Err(Fault::new(
                    FaultCode::BadOptions,
                    "L-key",
                    "unsupported hex size",
                ));
            }
        };
        let (reach, free) = match engaged {
            EngagedArm::Short => (short, long),
            EngagedArm::Long => (long, short),
        };
        Self::new(
            RecessKind::HexSocket,
            depth,
            DimensionalSource::Synthetic(format!("{flats} short-series L-key, full sweep")),
            ToolSegment::new(diameter, depth)?,
            ToolSegment::new(diameter, mm(reach) - diameter - depth)?,
            None,
            ToolOuter::LKey {
                engaged,
                // Reserve the full outside dimension as a conservative radius.
                sweep: ToolSegment::new(mm(free * 2.0), diameter)?,
            },
        )
    }

    /// Socket reaching the foot of a catalog bolt head, with extension and
    /// ratchet head. The lever beyond the head is outside this model.
    pub fn socket_with_extension(bolt: Fastener, extension_length: Length) -> Result<Self> {
        let outside = bolt.tool_diameter(DriveTool::Socket)?;
        // A 1/4-inch square spans 6.35 * sqrt(2) mm across the corners.
        // Allow for end fittings within the socket's outside diameter.
        let extension = mm(11.0).min(outside);
        Self::new(
            RecessKind::HexBolt,
            bolt.head().height,
            DimensionalSource::Synthetic(format!(
                "{} socket with assumed extension and ratchet head",
                bolt.head().across_flats
            )),
            ToolSegment::new(outside, mm(16.0))?,
            ToolSegment::new(extension, extension_length)?,
            None,
            ToolOuter::Cylinder(ToolSegment::new(mm(26.0), mm(12.0))?),
        )
    }
}

fn hex_dimensions(screw: Fastener) -> Result<(Length, Length)> {
    let diameter = screw.tool_diameter(DriveTool::HexKey)?;
    let depth = screw
        .head()
        .socket_depth
        .ok_or_else(|| Fault::new(FaultCode::BadOptions, "hex tool", "expected a socket depth"))?;
    Ok((diameter, depth))
}

impl Profile {
    fn handle(&self) -> ToolSegment {
        match self.outer {
            ToolOuter::Cylinder(segment) | ToolOuter::LKey { sweep: segment, .. } => segment,
        }
    }

    fn segments(&self) -> impl Iterator<Item = ToolSegment> {
        [
            Some(self.tip),
            Some(self.shaft),
            self.collar,
            Some(self.handle()),
        ]
        .into_iter()
        .flatten()
    }
}

fn revolve(segments: impl Iterator<Item = ToolSegment>) -> Result<Solid> {
    // Collapse tiny radial steps outward, keeping the full axial extent.
    let mut runs: Vec<(Length, Length)> = Vec::new();
    let mut z = Length::ZERO;
    for segment in segments {
        let mut radius = segment.diameter * 0.5;
        z += segment.length;
        while let Some(&(last, _)) = runs.last() {
            // Include rounding in the subtraction at the tolerance boundary.
            if (last - radius).abs() > mm(MIN_EDGE) + last.max(radius) * f64::EPSILON {
                break;
            }
            radius = radius.max(last);
            runs.pop();
        }
        runs.push((radius, z));
    }
    let mut outline = vec![Point2::ORIGIN];
    let mut start = Length::ZERO;
    for (radius, end) in runs {
        outline.push(Point2::new(radius, start));
        outline.push(Point2::new(radius, end));
        start = end;
    }
    outline.push(Point2::new(Length::ZERO, z));
    let upright = Plane::facing(Point3::ORIGIN, -Direction::Y)?;
    Loop::polygon(&outline)?
        .drawing()
        .revolve_on(upright, Direction::Z, degrees(360.0))
}
