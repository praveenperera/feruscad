//! Stepped tool envelopes in fastener coordinates, with +Z pointing out of the head.
//!
//! These solids describe space alone. They establish neither torque capacity nor
//! clearance for a hand. All built-in dimensions are synthetic estimates. Contact
//! with an outer envelope alone does not establish contact with a real tool.

use crate::{
    Direction, Fault, FaultCode, Length, Loop, Plane, Point2, Point3, Result, Solid, degrees, mm,
};

/// Where the envelope dimensions came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DimensionalSource {
    /// Standard and edition describing the outer dimensions.
    Standard(String),
    /// Identification of the measured tool or measurement record.
    Measured(String),
    /// Assumption used to reserve space, possibly more than the tool occupies.
    ConservativeEstimate(String),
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

impl ToolSegment {
    /// Both dimensions must be finite and strictly positive.
    pub fn new(diameter: Length, length: Length) -> Result<Self> {
        positive(diameter, "tool diameter")?;
        positive(length, "tool length")?;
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

/// Coaxial space occupied by a fully engaged tool, starting at the end of its tip.
///
/// The engagement datum is Z = 0. The head face is at the engagement depth.
/// To place the solid relative to that face, shift it down by the depth once.
/// Exclude the driven fastener itself from obstacles. An envelope models neither
/// torque capacity nor room for a hand.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolEnvelope {
    recess: RecessKind,
    engagement_depth: Length,
    source: DimensionalSource,
    tip: ToolSegment,
    shaft: ToolSegment,
    collar: Option<ToolSegment>,
    handle: ToolSegment,
    engaged_arm: Option<EngagedArm>,
}

impl ToolEnvelope {
    /// Records measured or specified dimensions in order from the engagement datum.
    /// The engaged portion must fit within the tip.
    pub fn new(
        recess: RecessKind,
        engagement_depth: Length,
        source: DimensionalSource,
        tip: ToolSegment,
        shaft: ToolSegment,
        collar: Option<ToolSegment>,
        handle: ToolSegment,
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
        | DimensionalSource::ConservativeEstimate(note)) = &source;
        if note.trim().is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "tool dimensions",
                "name their source",
            ));
        }
        Ok(Self {
            recess,
            engagement_depth,
            source,
            tip,
            shaft,
            collar,
            handle,
            engaged_arm: None,
        })
    }

    /// Mating feature.
    pub fn recess(&self) -> RecessKind {
        self.recess
    }

    /// Distance from the end of the tip to the head face.
    pub fn engagement_depth(&self) -> Length {
        self.engagement_depth
    }

    /// Provenance for the entire profile.
    pub fn source(&self) -> &DimensionalSource {
        &self.source
    }

    /// Bit or outside of the socket.
    pub fn tip(&self) -> ToolSegment {
        self.tip
    }

    /// Shaft, engaged key arm beyond the tip, or extension.
    pub fn shaft(&self) -> ToolSegment {
        self.shaft
    }

    /// Optional transition from shaft to handle.
    pub fn collar(&self) -> Option<ToolSegment> {
        self.collar
    }

    /// Grip, free arm sweep, or ratchet head.
    pub fn handle(&self) -> ToolSegment {
        self.handle
    }

    /// The arm inserted into the recess for an L-key.
    pub fn engaged_arm(&self) -> Option<EngagedArm> {
        self.engaged_arm
    }

    /// Outside radius of the full circle reserved for an L-key's free arm.
    pub fn sweep_radius(&self) -> Option<Length> {
        self.engaged_arm.map(|_| self.handle.diameter * 0.5)
    }

    /// All occupied sections in order from the engagement datum outward.
    pub fn segments(&self) -> impl Iterator<Item = ToolSegment> {
        [
            Some(self.tip),
            Some(self.shaft),
            self.collar,
            Some(self.handle),
        ]
        .into_iter()
        .flatten()
    }

    /// Revolves a single stepped outline, merging consecutive equal diameters.
    /// The geometry has the usual faceting tolerance of an SDK revolution.
    pub fn solid(&self) -> Result<Solid> {
        let mut outline = vec![Point2::ORIGIN];
        let mut z = Length::ZERO;
        let mut previous = Length::ZERO;
        for segment in self.segments() {
            let radius = segment.diameter * 0.5;
            if radius != previous {
                if previous != Length::ZERO {
                    outline.push(Point2::new(previous, z));
                }
                outline.push(Point2::new(radius, z));
                previous = radius;
            }
            z += segment.length;
        }
        outline.push(Point2::new(previous, z));
        outline.push(Point2::new(Length::ZERO, z));
        let upright = Plane::facing(Point3::ORIGIN, -Direction::Y)?;
        Loop::polygon(&outline)?
            .drawing()
            .revolve_on(upright, Direction::Z, degrees(360.0))
    }

    fn driver(recess: RecessKind, name: String, bit: Length, shaft: Length) -> Result<Self> {
        Self::new(
            recess,
            mm(2.0),
            DimensionalSource::ConservativeEstimate(format!("synthetic {name} driver")),
            ToolSegment::new(bit, mm(5.0))?,
            ToolSegment::new(shaft, mm(35.0))?,
            Some(ToolSegment::new(mm(9.0), mm(4.0))?),
            ToolSegment::new(mm(18.0), mm(62.0))?,
        )
    }

    /// Precision driver sized across the flats of its hex bit.
    pub fn precision_hex_driver(size: Length) -> Result<Self> {
        let bit = hex_diameter(size)?;
        Self::driver(
            RecessKind::HexSocket,
            format!("{size} hex"),
            bit,
            bit.max(mm(4.0)),
        )
    }

    /// Cross driver with a slender shaft.
    pub fn phillips_driver(size: PhillipsSize) -> Result<Self> {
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
        )
    }

    /// Six-lobed driver with a slender shaft.
    pub fn torx_driver(size: TorxSize) -> Result<Self> {
        let (bit, shaft) = match size {
            TorxSize::T10 => (2.8, 4.0),
            TorxSize::T15 => (3.4, 4.0),
            TorxSize::T20 => (4.0, 5.0),
            TorxSize::T25 => (4.6, 5.0),
        };
        Self::driver(RecessKind::Torx, format!("{size:?}"), mm(bit), mm(shaft))
    }

    /// Hex key sized across flats. The disk at the bend reserves a full turn,
    /// including the outer edge of the free arm.
    pub fn hex_l_key(size: Length, engaged_arm: EngagedArm) -> Result<Self> {
        let diameter = hex_diameter(size)?;
        let (reach, free) = match engaged_arm {
            EngagedArm::Short => (mm(18.0), mm(72.0)),
            EngagedArm::Long => (mm(72.0), mm(18.0)),
        };
        let depth = mm(2.0);
        let mut key = Self::new(
            RecessKind::HexSocket,
            depth,
            DimensionalSource::ConservativeEstimate(format!("synthetic {size} L-key, full sweep")),
            ToolSegment::new(diameter, depth)?,
            ToolSegment::new(diameter, reach - depth)?,
            None,
            ToolSegment::new(free * 2.0 + diameter, diameter)?,
        )?;
        key.engaged_arm = Some(engaged_arm);
        Ok(key)
    }

    /// Socket sized across the bolt flats, with an extension and a ratchet head.
    /// The ratchet lever beyond the head is outside this model.
    pub fn socket_with_extension(size: Length, extension_length: Length) -> Result<Self> {
        let outside = hex_diameter(size)? + mm(5.0);
        Self::new(
            RecessKind::HexBolt,
            mm(4.0),
            DimensionalSource::ConservativeEstimate(format!(
                "synthetic {size} socket and ratchet head"
            )),
            ToolSegment::new(outside, mm(16.0))?,
            ToolSegment::new(mm(6.0), extension_length)?,
            None,
            ToolSegment::new(mm(26.0), mm(12.0))?,
        )
    }
}

fn hex_diameter(across_flats: Length) -> Result<Length> {
    positive(across_flats, "hex size")?;
    Ok(across_flats * (1.0 / degrees(30.0).cos()))
}
