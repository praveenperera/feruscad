//! What a printer does to sizes

mod exclude;
mod margin;
mod material;
mod patch;
mod profile;

use std::fmt;
use std::ops::RangeInclusive;

use feruscad_kernel::{LayerHeight, LongestBridge, V2};
use feruscad_units::{Angle, Clearance, Length, Positive, Quantity};

pub use exclude::BlockedArea;
pub(crate) use margin::PrintArea;
pub use margin::{BedEdges, BedMargin};
pub use material::Material;
pub(crate) use patch::{Patch, Taken};

use crate::checks::OVERHANG_DEGREES;
use crate::digest::{Digest, Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::filament::Filament;
use crate::joint::Joint;
use crate::place::Direction;

/// How tight two printed parts sit in each other
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Goes together with force and stays, such as a pin for good
    Press,
    /// Goes together by hand and holds by friction, such as a plug
    Snug,
    /// Moves freely without wobbling much, such as a drawer or a lid
    Sliding,
    /// Drops in or turns with room to spare, such as a hinge
    Loose,
}

impl Fit {
    /// All classes, from tight to loose
    pub const ALL: [Self; 4] = [Self::Press, Self::Snug, Self::Sliding, Self::Loose];

    /// The name in profiles and reports
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Snug => "snug",
            Self::Sliding => "sliding",
            Self::Loose => "loose",
        }
    }
}

impl fmt::Display for Fit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Digested for Fit {
    fn digest_into(&self, d: &mut Digester) {
        d.text(self.as_str());
    }
}

/// The room between two walls: as the printer needs it for a class, or a number that no printer
/// changes
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    /// What the printer needs for the class
    Fit(Fit),
    /// Exactly this much
    Exact(Clearance),
}

impl From<Fit> for Gap {
    fn from(fit: Fit) -> Self {
        Self::Fit(fit)
    }
}

impl From<Clearance> for Gap {
    fn from(gap: Clearance) -> Self {
        Self::Exact(gap)
    }
}

impl Digested for Gap {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Fit(fit) => {
                d.text("fit");
                fit.digest_into(d);
            }
            Self::Exact(gap) => {
                d.text("exact");
                gap.gap().digest_into(d);
            }
        }
    }
}

/// The space that a printer can print in
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    /// From left to right
    pub width: Length,
    /// From front to back
    pub depth: Length,
    /// From the bed up
    pub height: Length,
}

/// Where a printer setting comes from
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrinterSource {
    /// A standard value used in the absence of better information
    Default,
    /// Published by the manufacturer
    ManufacturerSpec,
    /// An estimate, including any number supplied without a source
    Estimate,
    /// A measurement on this printer
    Measured,
    /// Variation observed across prints
    MeasuredVariation,
}

impl PrinterSource {
    /// The name in profiles and reports
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::ManufacturerSpec => "manufacturer_spec",
            Self::Estimate => "estimate",
            Self::Measured => "measured",
            Self::MeasuredVariation => "measured_variation",
        }
    }
}

impl Digested for PrinterSource {
    fn digest_into(&self, d: &mut Digester) {
        // preserve the original absent and supplied encodings for unannotated profiles
        match self {
            Self::Default => false.digest_into(d),
            Self::Estimate => true.digest_into(d),
            other => d.text(other.as_str()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Setting<T = Length> {
    value: T,
    source: PrinterSource,
}

impl<T> Setting<T> {
    fn estimate(value: T) -> Self {
        Self {
            value,
            source: PrinterSource::Estimate,
        }
    }
}

impl<T: Digested> Digested for Setting<T> {
    fn digest_into(&self, d: &mut Digester) {
        let Self { value, source } = self;
        d.all(&[value, source]);
    }
}

fn assumed(mm: f64) -> Setting {
    Setting {
        value: Length::mm(mm),
        source: PrinterSource::Default,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Margin {
    value: BedMargin,
    /// In the order of `BedMargin::named`. None for an edge that the profile does not name
    sources: [Option<PrinterSource>; 4],
}

impl Margin {
    /// Whether it says no more than the plain numbers of a profile without sources, which could
    /// leave edges out too
    fn is_plain(&self) -> bool {
        let mut named = self.sources.iter().flatten();
        named.all(|source| *source == PrinterSource::Estimate)
    }

    /// The source of each edge, which is a default for one that nobody named
    fn edge_sources(&self) -> [PrinterSource; 4] {
        self.sources
            .map(|own| own.unwrap_or(PrinterSource::Default))
    }
}

/// What a printer does to sizes, with a source for each setting
#[derive(Clone, Debug, PartialEq)]
pub struct Printer {
    name: Option<String>,
    bed: [Setting; 3],
    /// In the order of `Fit::ALL`
    gaps: [Setting; 4],
    hole: Setting,
    relief: Setting,
    layer: Setting,
    /// What profiles could not say from the start. None for what nobody gave
    margin: Option<Margin>,
    blocked: Vec<Setting<BlockedArea>>,
    nozzle: Option<Setting>,
    /// From upright
    overhang: Option<Setting<Angle>>,
    bridge: Option<Setting>,
    /// In the order of `Material::ALL`
    bias: [Option<Setting>; 4],
}

impl Digested for Printer {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            name,
            bed,
            gaps,
            hole,
            relief,
            layer,
            margin,
            blocked,
            nozzle,
            overhang,
            bridge,
            bias,
        } = self;
        d.all(&[name, bed, gaps, hole, relief, layer]);
        if let Some(margin) = margin {
            d.added("bed margin", Some(&margin.value));
            // keep the digest of margins in earlier profiles
            let sources = (!margin.is_plain()).then(|| margin.edge_sources());
            d.added("margin sources", sources.as_ref());
        }
        d.added(
            "blocked bed areas",
            (!blocked.is_empty()).then_some(blocked),
        );
        optional(d, "nozzle", nozzle.as_ref());
        optional(d, "most overhang", overhang.as_ref());
        optional(d, "longest bridge", bridge.as_ref());
        for (material, by) in Material::ALL.iter().zip(bias) {
            optional(d, &format!("bias for {}", material.as_str()), by.as_ref());
        }
    }
}

// keep the digest of optional values in earlier profiles
fn optional<T: Digested>(d: &mut Digester, name: &str, setting: Option<&Setting<T>>) {
    if let Some(Setting { value, source }) = setting {
        d.added(name, Some(value));
        if *source != PrinterSource::Estimate {
            d.added("source", Some(source));
        }
    }
}

/// Comes first in the digest of a profile, with the number of the way that values are written into it
const PROFILE_MARK: &str = "feruscad printer 1";

/// The least gap that keeps two parts apart, in mm. A check of a clearance allows 0.02 mm of error,
/// and has to tell the gap from none
pub(crate) const LEAST_GAP: f64 = 0.03;

/// The gap of a snug fit on a printer that nobody has measured, in mm
const DEFAULT_SNUG: f64 = 0.1;

/// What each value may be, in mm
const BED_RANGE: RangeInclusive<f64> = 20.0..=5000.0;
const BLOCKED_RANGE: RangeInclusive<f64> = 0.0..=5000.0;
const HOLE_RANGE: RangeInclusive<f64> = -1.0..=2.0;
const RELIEF_RANGE: RangeInclusive<f64> = 0.0..=1.0;
const LAYER_RANGE: RangeInclusive<f64> = 0.05..=1.0;
const MARGIN_RANGE: RangeInclusive<f64> = 0.0..=5000.0;
const NOZZLE_RANGE: RangeInclusive<f64> = 0.1..=2.0;
const BRIDGE_RANGE: RangeInclusive<f64> = 0.0..=200.0;
const BIAS_RANGE: RangeInclusive<f64> = -0.5..=0.5;
/// In degrees from upright
const OVERHANG_RANGE: RangeInclusive<f64> = 15.0..=80.0;

/// The nozzle that most printers come with, in mm
pub(crate) const USUAL_NOZZLE: f64 = 0.4;

/// Only parts that go together with force may overlap. A printer that prints walls a little inside of
/// where they are drawn can need no gap at all for the others
fn gap_range(fit: Fit) -> RangeInclusive<f64> {
    let least = if fit == Fit::Press { -0.5 } else { 0.0 };
    least..=2.0
}

/// The first class whose gap is smaller than that of the tighter one before it, and that one
fn out_of_order(gaps: &[Setting; 4]) -> Option<(usize, usize)> {
    (1..4)
        .find(|&i| gaps[i].value < gaps[i - 1].value)
        .map(|i| (i, i - 1))
}

/// The least that a piece of a split part has of its length without its joint, in mm
const LEAST_SHARE: f64 = 1.0;

/// Room between blocked areas that is no wider than this comes from rounding, in mm
const ROUNDING: f64 = 1e-6;

/// The room between parts on the bed and beside them, in mm
pub(crate) const SPACING: f64 = 5.0;

impl Printer {
    /// A printer that nobody has measured, with a bed of 256 mm each way
    pub fn unmeasured() -> Self {
        Self {
            name: None,
            bed: [assumed(256.0); 3],
            gaps: [0.0, DEFAULT_SNUG, 0.2, 0.3].map(assumed),
            hole: assumed(0.2),
            relief: assumed(0.15),
            layer: assumed(0.2),
            margin: None,
            blocked: Vec::new(),
            nozzle: None,
            overhang: None,
            bridge: None,
            bias: [None; 4],
        }
    }

    /// Reads a profile from JSON. What it leaves out stays a default
    ///
    /// `docs/printers.md` says what goes into one. A field that no profile has is refused, as a
    /// slip in its name would leave a default in place of a measured value
    pub fn parse(text: &str) -> Result<Self> {
        profile::read(text)
    }

    /// The same with a bed of its own size, which has to leave room inside of the bed margin and
    /// beside the blocked areas
    pub fn with_bed(self, bed: Bed) -> Result<Self> {
        let take = |name: &str, x: Length| given(&format!("bed {name}"), x, BED_RANGE);
        let made = Self {
            bed: [
                take("width", bed.width)?,
                take("depth", bed.depth)?,
                take("height", bed.height)?,
            ],
            ..self
        };
        made.with_room()
    }

    /// The same printer, unless its margin and its blocked areas do not go with its bed or leave no
    /// room on it
    fn with_room(self) -> Result<Self> {
        let area = self.area();
        area.margin.check(area.bed)?;
        if area.blocked.len() > exclude::MOST_AREAS {
            let reason = format!(
                "there are {} of them, and a printer has up to {}",
                area.blocked.len(),
                exclude::MOST_AREAS
            );
            return Err(Fault::new(FaultCode::TooLarge, exclude::SUBJECT, reason));
        }
        area.blocked()
            .try_for_each(|(own, _)| own.check(area.bed))?;
        let is_usable = |size: V2| size.x > ROUNDING && size.y > ROUNDING;
        if !area.free().into_iter().any(|own| is_usable(own.size())) {
            let reason = "the bed has no room left beside its blocked areas and its margins";
            return Err(Fault::new(FaultCode::OutOfRange, exclude::SUBJECT, reason));
        }
        Ok(self)
    }

    /// The same with a strip along the edges of the bed that no part may reach into, such as for a
    /// purge line or clips. Refuses one that leaves no room on the bed
    ///
    /// ```
    /// use feruscad::{BedMargin, Printer, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let printer = Printer::unmeasured().with_bed_margin(BedMargin::uniform(mm(15.0))?)?;
    /// assert_eq!(printer.bed_margin().front(), mm(15.0));
    /// let all = BedMargin::uniform(mm(128.0))?;
    /// assert!(printer.with_bed_margin(all).is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_bed_margin(self, margin: BedMargin) -> Result<Self> {
        let made = Self {
            margin: Some(Margin {
                value: margin,
                sources: [Some(PrinterSource::Estimate); 4],
            }),
            ..self
        };
        made.with_room()
    }

    /// The same with these rectangles of the bed that no part may reach into, in place of those that
    /// it had. A printer has up to 32 of them. Refuses one that is not on the bed, and those that
    /// leave no room on it
    ///
    /// ```
    /// use feruscad::{BlockedArea, Printer, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let corner = BlockedArea::new([mm(0.0), mm(18.0)], [mm(0.0), mm(28.0)])?;
    /// let printer = Printer::unmeasured().with_blocked_areas([corner])?;
    /// assert!(printer.blocked_areas().eq([corner]));
    /// let all = BlockedArea::new([mm(0.0), mm(256.0)], [mm(0.0), mm(256.0)])?;
    /// assert!(printer.with_blocked_areas([all]).is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_blocked_areas(self, areas: impl IntoIterator<Item = BlockedArea>) -> Result<Self> {
        let made = Self {
            blocked: areas.into_iter().map(Setting::estimate).collect(),
            ..self
        };
        made.with_room()
    }

    /// The same with the diameter of its nozzle, from 0.1 to 2 mm. The check of thin walls asks for
    /// what it can lay down
    pub fn with_nozzle(self, diameter: Length) -> Result<Self> {
        let nozzle = given("nozzle", diameter, NOZZLE_RANGE)?;
        Ok(Self {
            nozzle: Some(nozzle),
            ..self
        })
    }

    /// The same with the farthest that a wall may lean out without supports, from upright and from 15
    /// to 80 degrees
    pub fn with_max_overhang(self, angle: Angle) -> Result<Self> {
        if !OVERHANG_RANGE.contains(&angle.in_degrees()) {
            let (least, most) = OVERHANG_RANGE.into_inner();
            let reason =
                format!("it lies outside of its range from {least} to {most} degrees from upright");
            let near = if angle.in_degrees() < least {
                least
            } else {
                most
            };
            let fault = Fault::new(FaultCode::OutOfRange, "max overhang", reason);
            return Err(fault.measured(angle, Angle::degrees(near)));
        }
        Ok(Self {
            overhang: Some(Setting::estimate(angle)),
            ..self
        })
    }

    /// The same with the longest bridge that it prints without supports, up to 200 mm
    pub fn with_max_bridge(self, length: Length) -> Result<Self> {
        let bridge = given("max bridge", length, BRIDGE_RANGE)?;
        Ok(Self {
            bridge: Some(bridge),
            ..self
        })
    }

    /// The same with what the gap of each class of fit needs more, or less, for parts of a material,
    /// from -0.5 to 0.5 mm on each side
    pub fn with_material_clearance_bias(self, material: Material, by: Length) -> Result<Self> {
        let mut bias = self.bias;
        let given = given(&format!("clearance bias for {material}"), by, BIAS_RANGE)?;
        bias[material as usize] = Some(given);
        Ok(Self { bias, ..self })
    }

    /// The same with an estimated gap for one class. A press fit may have a gap below zero, which is
    /// an overlap
    ///
    /// Give looser classes first when they get wider, as no class may be tighter than the one
    /// before it
    pub fn with_gap(self, fit: Fit, gap: Length) -> Result<Self> {
        let place = fit as usize;
        let mut gaps = self.gaps;
        gaps[place] = given(&format!("{fit} gap"), gap, gap_range(fit))?;
        if let Some((i, before)) = out_of_order(&gaps) {
            let reason = format!(
                "the gap for {} is smaller than the one for {}",
                Fit::ALL[i],
                Fit::ALL[before]
            );
            let found = gaps[i].value;
            return Err(Fault::new(FaultCode::BadOptions, "printer", reason)
                .measured(found, gaps[before].value));
        }
        Ok(Self { gaps, ..self })
    }

    /// The same with an estimated allowance for round holes, which come out smaller than modeled
    pub fn with_hole_allowance(self, by: Length) -> Result<Self> {
        Ok(Self {
            hole: given("hole allowance", by, HOLE_RANGE)?,
            ..self
        })
    }

    /// The same with a name, for the report
    #[must_use]
    pub fn named(self, name: &str) -> Self {
        Self {
            name: Some(name.trim().into()),
            ..self
        }
    }

    /// The digest of the whole profile: every value, whether somebody gave it, and the name
    ///
    /// Equal profiles have equal digests on every machine. It is for telling profiles apart, as in
    /// the `profile_digest` of a [print record](crate::feedback::Setup), and covers no settings of
    /// the slicer
    ///
    /// ```
    /// use feruscad::{Printer, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let usual = Printer::unmeasured();
    /// let own = usual.clone().with_hole_allowance(mm(0.15))?;
    /// assert_eq!(own.digest(), own.clone().digest());
    /// assert_ne!(own.digest(), usual.digest());
    /// # Ok(())
    /// # }
    /// ```
    pub fn digest(&self) -> Digest {
        let mut d = Digester::default();
        d.text(PROFILE_MARK);
        self.digest_into(&mut d);
        d.end()
    }

    /// The name, if it has one
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The space between two walls that face each other. Below zero, they overlap by that much
    ///
    /// It is for one side, so a square peg is twice this narrower than its hole
    pub fn gap(&self, gap: impl Into<Gap>) -> Length {
        match gap.into() {
            Gap::Fit(fit) => self.gaps[fit as usize].value,
            Gap::Exact(gap) => gap.gap(),
        }
    }

    /// The same for a wall of a filament, whose material may need another gap
    ///
    /// The bias of the material goes on top of each class, and an exact gap stays as it is. The
    /// checks ask for the same, so a model whose parts name a material takes its gaps from here
    ///
    /// Between two walls of different filaments they ask for the larger one of both gaps
    ///
    /// ```
    /// use feruscad::{Color, Filament, Fit, Material, Printer, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let printer = Printer::unmeasured().with_material_clearance_bias(Material::Petg, mm(0.05))?;
    /// let petg = Filament::new(1, "White PETG", Color::rgb(255, 255, 255))?;
    /// assert_eq!(printer.gap_in(Fit::Sliding, &petg), mm(0.25));
    /// assert_eq!(printer.gap(Fit::Sliding), mm(0.2));
    /// # Ok(())
    /// # }
    /// ```
    pub fn gap_in(&self, gap: impl Into<Gap>, filament: &Filament) -> Length {
        self.gap_with(gap.into(), self.bias_for([Some(filament)]))
    }

    /// The gap with a bias on top, unless it is one that no printer changes
    pub(crate) fn gap_with(&self, gap: Gap, bias: Length) -> Length {
        match gap {
            Gap::Fit(_) => self.gap(gap) + bias,
            Gap::Exact(_) => self.gap(gap),
        }
    }

    /// How much more the gap of each class needs on one side for parts of this material. Below zero,
    /// it needs less, and zero when nobody gave one
    pub fn material_clearance_bias(&self, material: Material) -> Length {
        self.bias[material as usize].map_or(Length::ZERO, |s| s.value)
    }

    /// How much wider a class of fit is between bodies of these filaments, with an entry for each
    /// body. The one that needs the most decides. A body without a filament, or with one of no known
    /// family, needs what is usual, and so do no bodies at all
    pub(crate) fn bias_for<'f>(
        &self,
        filaments: impl IntoIterator<Item = Option<&'f Filament>>,
    ) -> Length {
        let bias = filaments.into_iter().map(|own| {
            let material = own.and_then(Filament::material);
            material.map_or(Length::ZERO, |m| self.material_clearance_bias(m))
        });
        bias.reduce(|a, b| if b > a { b } else { a })
            .unwrap_or(Length::ZERO)
    }

    /// The diameter to model for a round hole that should measure `diameter` after printing, since
    /// holes shrink
    ///
    /// It is for a hole that stands upright on the bed. Use [`Self::hole_along`] to check
    /// whether the allowance applies in a chosen print orientation
    pub fn hole(&self, diameter: Length) -> Length {
        diameter + self.hole.value
    }

    /// The modeled diameter for an axis in bed coordinates, or none outside the upright
    /// allowance's coverage. The source of the allowance can still be a printer default
    pub fn hole_along(&self, diameter: Length, axis: Direction) -> Option<Length> {
        Self::upright_hole(axis).then(|| self.hole(diameter))
    }

    pub(crate) fn upright_hole(axis: Direction) -> bool {
        // allow roundoff from a rigid rotation onto the bed
        axis.x().abs() < 1e-12 && axis.y().abs() < 1e-12
    }

    /// The space that it can print in
    pub fn bed(&self) -> Bed {
        let [width, depth, height] = self.bed.map(|s| s.value);
        Bed {
            width,
            depth,
            height,
        }
    }

    /// The strip along its edges that parts keep free
    pub fn bed_margin(&self) -> BedMargin {
        self.margin.map_or(BedMargin::ZERO, |m| m.value)
    }

    /// Whether somebody gave that strip, also when it is zero, and it is no default
    pub fn has_own_bed_margin(&self) -> bool {
        self.margin.is_some()
    }

    /// The rectangles of the bed that parts keep out of
    pub fn blocked_areas(&self) -> impl ExactSizeIterator<Item = BlockedArea> {
        self.blocked.iter().map(|s| s.value)
    }

    /// The bed with its margin and its blocked areas
    pub(crate) fn area(&self) -> PrintArea<'_> {
        PrintArea {
            bed: self.bed(),
            margin: self.bed_margin(),
            blocked: &self.blocked,
        }
    }

    /// The diameter of its nozzle, which is 0.4 mm when nobody gave one
    pub fn nozzle(&self) -> Length {
        self.nozzle.map_or(Length::mm(USUAL_NOZZLE), |s| s.value)
    }

    /// The farthest that a wall may lean out without supports, from upright. It is 50 degrees when
    /// nobody gave one
    pub fn max_overhang(&self) -> Angle {
        let usual = Angle::degrees(90.0 - OVERHANG_DEGREES);
        self.overhang.map_or(usual, |s| s.value)
    }

    /// The longest bridge that it prints without supports, if somebody gave one. Without it, checks
    /// take 20 mm
    pub fn max_bridge(&self) -> Option<Length> {
        self.bridge.map(|s| s.value)
    }

    /// The longest bridge that checks let pass without supports
    pub(crate) fn longest_bridge(&self) -> LongestBridge {
        self.max_bridge().map_or(LongestBridge::USUAL, |length| {
            LongestBridge::new(length.in_mm()).expect("the profile keeps its bridge in range")
        })
    }

    /// The height of the first layer
    pub fn first_layer(&self) -> Length {
        self.layer.value
    }

    /// The height of a layer for checks. A slicer takes thinner ones than the first where it wants
    pub(crate) fn thin_layer(&self) -> LayerHeight {
        LayerHeight::new(self.layer.value.in_mm().min(0.2))
            .expect("the profile keeps its layers in range")
    }

    /// How much wider than modeled the first layer comes out on each side
    pub fn first_layer_spread(&self) -> Length {
        self.relief.value
    }

    /// How many pieces a length needs, so that each one fits on the bed in any turn by 90 degrees,
    /// with 5 mm to spare on both sides inside of the bed margin and beside the blocked areas. A piece
    /// that is wide too may still have no room beside a blocked area, which the check of the bed tells
    ///
    /// Dovetails and fixed pins make a piece longer, so it takes the joint of the seams too. Refuses
    /// a length that is no number above zero, and a joint that takes up the whole bed
    pub fn pieces_for(&self, length: Length, joint: &Joint) -> Result<usize> {
        let length = Positive::new(length).map_err(|e| Fault::from(e).about("pieces, length"))?;
        let length = length.get().in_mm();
        let free = self.area().free();
        let longest =
            |along: fn(V2) -> f64| free.iter().map(|f| along(f.size())).fold(0.0, f64::max);
        let room = longest(|size| size.x).min(longest(|size| size.y)) - 2.0 * SPACING;
        if length <= room + 1e-9 {
            return Ok(1);
        }
        let reach = joint.reach().in_mm();
        let left = room - reach;
        if left < LEAST_SHARE {
            let reason = format!(
                "a joint that reaches {} into its neighbor leaves no room for a piece on the bed",
                joint.reach()
            );
            return Err(Fault::new(FaultCode::OutOfRange, "pieces, joint", reason)
                .measured(joint.reach(), Length::mm((room - LEAST_SHARE).max(0.0))));
        }
        Ok((length / left - 1e-9).ceil() as usize)
    }

    /// The source of the setting used for each print effect
    pub(crate) fn effect_setting(
        &self,
        effect: crate::PrintEffect,
    ) -> (&'static str, Length, PrinterSource) {
        use crate::PrintEffect;
        let (name, setting) = match effect {
            PrintEffect::Outline => self.wall_spread(),
            PrintEffect::Layers => ("first_layer.height_mm", self.layer),
            PrintEffect::Hole => ("hole_allowance_mm", self.hole),
            PrintEffect::FirstLayer => ("first_layer.relief_mm", self.relief),
        };
        (name, setting.value, setting.source)
    }

    /// The tightest class whose gap says how far walls can be off. One without a gap holds by how walls
    /// come out on average, and says nothing about how much they vary
    fn wall_spread(&self) -> (&'static str, Setting) {
        [
            ("fits_mm.snug", Fit::Snug),
            ("fits_mm.sliding", Fit::Sliding),
            ("fits_mm.loose", Fit::Loose),
        ]
        .into_iter()
        .map(|(name, fit)| (name, self.gaps[fit as usize]))
        .find(|(_, gap)| gap.value.in_mm() >= LEAST_GAP)
        .unwrap_or(("fits_mm.snug", assumed(DEFAULT_SNUG)))
    }

    /// Every setting in profile order, including defaults for omitted fields. Blocked areas come
    /// last, with four distances each
    pub fn settings(&self) -> Vec<PrinterValue> {
        let bed = ["width", "depth", "height"]
            .iter()
            .zip(self.bed)
            .map(|(name, s)| (format!("bed_mm.{name}"), s));
        let gaps = Fit::ALL
            .iter()
            .zip(self.gaps)
            .map(|(fit, s)| (format!("fits_mm.{fit}"), s));
        let rest = [
            ("hole_allowance_mm", self.hole),
            ("first_layer.relief_mm", self.relief),
            ("first_layer.height_mm", self.layer),
        ];
        let margin = self
            .bed_margin()
            .named()
            .into_iter()
            .enumerate()
            .map(|(i, (edge, by))| {
                PrinterValue::optional(
                    format!("{MARGIN}.{edge}"),
                    by,
                    self.margin.map(|m| m.edge_sources()[i]),
                )
            });
        let single = [
            PrinterValue::optional(
                "nozzle_mm".into(),
                self.nozzle(),
                self.nozzle.map(|s| s.source),
            ),
            PrinterValue::optional(
                "max_overhang_deg".into(),
                self.max_overhang(),
                self.overhang.map(|s| s.source),
            ),
            PrinterValue::optional(
                "max_bridge_mm".into(),
                Length::mm(self.longest_bridge().mm()),
                self.bridge.map(|s| s.source),
            ),
        ];
        let bias = Material::ALL.map(|m| {
            PrinterValue::optional(
                format!("{BIAS}.{}", m.as_str()),
                self.material_clearance_bias(m),
                self.bias[m as usize].map(|s| s.source),
            )
        });
        let blocked = self.blocked.iter().enumerate().flat_map(|(i, s)| {
            s.value.named().map(|(name, by)| {
                PrinterValue::optional(format!("{BLOCKED}.{i}.{name}"), by, Some(s.source))
            })
        });
        bed.chain(gaps)
            .chain(rest.map(|(name, s)| (name.into(), s)))
            .map(|(name, s)| PrinterValue {
                name,
                value: s.value.into(),
                source: s.source,
                presence: Presence::Required,
            })
            .chain(margin)
            .chain(single)
            .chain(bias)
            .chain(blocked)
            .collect()
    }

    /// Every length with its name in a profile, and with a default for each missing required field
    ///
    /// Those that a profile may leave out without being incomplete are only here when it has them, such
    /// as the margin of the bed. [`Self::left_out`] names the others
    pub fn values(&self) -> Vec<(String, Length)> {
        let known = |own: PrinterValue| {
            let length = own.value.typed().ok()?;
            (own.presence != Presence::Omitted).then_some((own.name, length))
        };
        self.settings().into_iter().filter_map(known).collect()
    }

    /// Required and supplied settings without measurements on the printer
    pub fn unmeasured_settings(&self) -> Vec<String> {
        self.settings()
            .into_iter()
            .filter(|s| {
                s.presence != Presence::Omitted
                    && matches!(
                        s.source,
                        PrinterSource::Default
                            | PrinterSource::ManufacturerSpec
                            | PrinterSource::Estimate
                    )
            })
            .map(|s| s.name)
            .collect()
    }

    /// Required settings that use defaults
    pub fn defaults(&self) -> Vec<String> {
        let all = self.settings().into_iter();
        all.filter(|own| own.presence == Presence::Required && own.source == PrinterSource::Default)
            .map(|own| own.name)
            .collect()
    }

    /// The names of the values that a profile may have and this one leaves out, such as `nozzle_mm`
    ///
    /// The checks go by their usual numbers then, and `report.json` marks them as defaults
    pub fn left_out(&self) -> Vec<String> {
        let all = self.settings().into_iter();
        all.filter(|own| own.presence == Presence::Omitted)
            .map(|own| own.name)
            .collect()
    }
}

/// The names of the fields of a profile that hold several values
const MARGIN: &str = "bed_margin_mm";
const BLOCKED: &str = "bed_exclude_areas_mm";
const BIAS: &str = "material_clearance_bias_mm";

/// A value of a printer for people and programs
#[derive(Clone, Debug, PartialEq)]
pub struct PrinterValue {
    /// The dotted name in a profile
    pub name: String,
    /// The quantity used in checks
    pub value: Quantity,
    /// Where the quantity comes from
    pub source: PrinterSource,
    presence: Presence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Required,
    Supplied,
    Omitted,
}

impl PrinterValue {
    fn optional(name: String, value: impl Into<Quantity>, source: Option<PrinterSource>) -> Self {
        Self {
            name,
            value: value.into(),
            source: source.unwrap_or(PrinterSource::Default),
            presence: if source.is_some() {
                Presence::Supplied
            } else {
                Presence::Omitted
            },
        }
    }
}

/// An unannotated value from an SDK caller
fn given(name: &str, value: Length, range: RangeInclusive<f64>) -> Result<Setting> {
    let mm = value.in_mm();
    if range.contains(&mm) {
        // no value is a zero below zero
        return Ok(Setting::estimate(Length::mm(mm + 0.0)));
    }
    let (least, most) = range.into_inner();
    let near = Length::mm(if mm < least { least } else { most });
    let reason = format!("it lies outside of its range from {least} mm to {most} mm");
    Err(Fault::new(FaultCode::OutOfRange, name, reason).measured(value, near))
}
