//! Parts of a design, and the bodies in them

mod bed;
mod fill;
mod paint;
mod role;

use std::sync::Arc;

use feruscad_kernel::{FaceName, V2};
use feruscad_units::{Area, Length, Typed, Volume};

use crate::assembly::PlacedBy;
use crate::bounds::Bounds3;
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::filament::Filament;
use crate::joint::Seam;
use crate::name::Name;
use crate::operation::Transform;
use crate::parametric::{DimPoint2, ScopeTag};
use crate::place::Move;
use crate::point::Point2;
use crate::print::{MOST_PLATES, check_brim};
use crate::printer::{Fit, Gap, Printer};
use crate::relief::{Relief, check_relief};
use crate::require::{GAP_WITHIN, GapLimits};
use crate::solid::Solid;
use crate::split::Whole;

pub(crate) use bed::check_bed;
pub use fill::{Infill, WallLoops};
pub use role::PartRole;
pub(crate) use role::{Hardware, Printing, Stock};

/// A piece of a part, such as the letters on a sign in a filament of their own
#[derive(Clone, Debug)]
pub struct Body {
    name: Name,
    solid: Solid,
    /// The one of its inside, if it is painted
    filament: Option<Filament>,
    /// The filaments of its faces, if there are several
    paint: Option<paint::Paint>,
}

impl Body {
    /// A body in one filament. It lies where it belongs in the part
    ///
    /// With `None` it prints with the filament of its part, from
    /// [`Part::with_filament`]. When the part has none either, the slicer takes its first slot
    pub fn new<'a>(
        name: &str,
        solid: &Solid,
        filament: impl Into<Option<&'a Filament>>,
    ) -> Result<Self> {
        Ok(Self {
            name: Name::new(name)?,
            solid: solid.clone(),
            filament: filament.into().cloned(),
            paint: None,
        })
    }

    /// The body of a part that has only this one
    pub(crate) fn plain(name: Name, solid: Solid, filament: Option<Filament>) -> Self {
        Self {
            name,
            solid,
            filament,
            paint: None,
        }
    }

    /// Its name
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Its shape, where it lies in the part
    pub fn solid(&self) -> &Solid {
        &self.solid
    }

    /// What it prints with, if somebody chose it. That of a painted body is the one of its inside, and
    /// [`filaments`](Self::filaments) has those of its faces too
    pub fn filament(&self) -> Option<&Filament> {
        self.filament.as_ref()
    }
}

impl Digested for Body {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            name,
            solid,
            filament,
            paint,
        } = self;
        d.all(&[name, solid, filament]);
        // a body in one filament is written as it always was
        if let Some(paint) = paint {
            paint.digest_into(d);
        }
    }
}

/// Where the slicer puts supports
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supports {
    /// Wherever something hangs over
    Everywhere,
    /// Only where they can stand on the bed
    FromBed,
    /// Nowhere
    Off,
}

impl Supports {
    /// Its name in the files of an export
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Everywhere => "everywhere",
            Self::FromBed => "from-bed",
            Self::Off => "off",
        }
    }
}

impl Digested for Supports {
    fn digest_into(&self, d: &mut Digester) {
        d.text(match self {
            Self::Everywhere => "everywhere",
            Self::FromBed => "from bed",
            Self::Off => "off",
        });
    }
}

/// The ring around the first layer that holds a tall part on the bed
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Brim {
    /// As the slicer sees fit
    Auto,
    /// Enable a brim using the slicer’s configured width.
    On,
    /// So wide
    Width(Length),
    /// None
    Off,
}

impl Brim {
    /// Its name in the files of an export, with the width in mm beside
    pub(crate) fn told(self) -> (&'static str, Option<f64>) {
        match self {
            Self::Auto => ("auto", None),
            Self::On => ("on", None),
            Self::Width(wide) => ("width", Some(wide.in_mm())),
            Self::Off => ("off", None),
        }
    }
}

impl Digested for Brim {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Auto => d.text("auto"),
            Self::On => d.text("on"),
            Self::Width(width) => {
                d.text("width");
                width.digest_into(d);
            }
            Self::Off => d.text("off"),
        }
    }
}

/// What a part is made of
#[derive(Clone, Debug)]
pub(crate) enum Make {
    /// Bodies that print as one object
    Bodies(Vec<Body>),
    /// Pieces that go together again, with at least one seam
    Split {
        whole: Solid,
        seams: Vec<Seam>,
        /// The turns of the first pieces, in place of the common one
        prints: Vec<Move>,
    },
}

/// The area on the bed that a part needs unless the design names another one, in mm²
pub(crate) const LEAST_CONTACT: f64 = 10.0;

/// Where a part goes on the plates
///
/// A spot is always on a plate, so one without the other cannot be asked for
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Berth {
    /// Wherever there is room
    Anywhere,
    /// On this plate, where there is room
    On(usize),
    /// On this plate, with the origin of the part at this place, counted from the middle of the bed
    At { plate: usize, spot: Point2 },
}

impl Digested for Berth {
    fn digest_into(&self, d: &mut Digester) {
        match *self {
            Self::Anywhere => d.count(0),
            Self::On(plate) => {
                d.count(1);
                d.count(plate);
            }
            Self::At { plate, spot } => {
                d.count(2);
                d.count(plate);
                d.all(&[&spot.x, &spot.y]);
            }
        }
    }
}

/// How a part prints and what its checks allow
#[derive(Clone, Debug)]
pub(crate) struct PartOptions {
    pub(crate) print: Move,
    /// The face that `print` lays on the bed, if the part was turned that way
    pub(crate) bed: Option<FaceName>,
    pub(crate) place: Move,
    pub(crate) berth: Berth,
    pub(crate) spot_dim: Option<Box<DimPoint2>>,
    pub(crate) auto_supports: bool,
    pub(crate) explicit_gap: bool,
    pub(crate) explicit_contact: bool,
    pub(crate) pieces: usize,
    /// The room that the pieces need to come apart
    pub(crate) body_gap: Gap,
    pub(crate) least_contact: Area,
    pub(crate) most_overhang: Option<Area>,
    pub(crate) most_reach: Option<Length>,
    pub(crate) most_mid_air: Option<usize>,
    pub(crate) least_width: Option<Length>,
    pub(crate) supports: Option<Supports>,
    pub(crate) brim: Option<Brim>,
    pub(crate) relief: Option<Relief>,
    pub(crate) walls: Option<WallLoops>,
    pub(crate) infill: Option<Infill>,
}

/// The room between bodies that print together, where nobody asks for another one
const USUAL_BODY_GAP: Gap = Gap::Fit(Fit::Sliding);

impl Default for PartOptions {
    fn default() -> Self {
        Self {
            print: Move::NONE,
            bed: None,
            place: Move::NONE,
            berth: Berth::Anywhere,
            spot_dim: None,
            auto_supports: false,
            explicit_gap: false,
            explicit_contact: false,
            pieces: 1,
            body_gap: USUAL_BODY_GAP,
            least_contact: Area::mm2(LEAST_CONTACT),
            most_overhang: None,
            most_reach: None,
            most_mid_air: None,
            least_width: None,
            supports: None,
            brim: None,
            relief: None,
            walls: None,
            infill: None,
        }
    }
}

impl PartOptions {
    /// Whether the model asks for supports, or says that it prints without them and how far it may hang over
    pub(crate) fn settles_supports(&self) -> bool {
        match self.supports {
            Some(Supports::Everywhere | Supports::FromBed) => true,
            Some(Supports::Off) => self.most_overhang.is_some() || self.most_reach.is_some(),
            None => false,
        }
    }

    /// The gap between the pieces of a part of this name that print together, with what the
    /// filaments of its bodies add to a class. None for a part in one piece
    ///
    /// Fails when the printer needs so little for them that pieces which touch would pass
    pub(crate) fn gap_apart(
        &self,
        name: &Name,
        bodies: &[Body],
        printer: &Printer,
    ) -> Result<Option<GapLimits>> {
        if self.pieces < 2 {
            return Ok(None);
        }
        let bias = printer.bias_for(bodies.iter().map(Body::filament));
        GapLimits::for_gap(printer, self.body_gap, bias, 0.0, GAP_WITHIN)
            .map(Some)
            .map_err(|e| body_gap_fault(name, e))
    }
}

fn body_gap_fault(name: &Name, fault: Fault) -> Fault {
    fault.about(format!("part {name}, body gap"))
}

impl Digested for PartOptions {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            print,
            bed,
            place,
            berth,
            spot_dim,
            auto_supports,
            // Capture preserves explicit defaults, but the exported part is identical.
            explicit_gap: _,
            explicit_contact: _,
            pieces,
            body_gap,
            least_contact,
            most_overhang,
            most_reach,
            most_mid_air,
            least_width,
            supports,
            brim,
            relief,
            walls,
            infill,
        } = self;
        if let Some(spot) = spot_dim {
            d.text("spot formulas");
            d.all(&[&spot.x, &spot.y]);
        }
        if *auto_supports {
            d.text("auto supports");
        }
        // a part without one is written as it always was
        if let Some(face) = bed {
            d.text("bed");
            d.text(face.feature_name());
            d.text(&face.to_string());
        }
        d.all(&[
            print,
            place,
            berth,
            pieces,
            least_contact,
            most_overhang,
            most_reach,
            most_mid_air,
            least_width,
            supports,
            brim,
        ]);
        d.added(
            "body gap",
            Some(body_gap).filter(|&&gap| gap != USUAL_BODY_GAP),
        );
        d.added("relief", relief.as_ref());
        d.added("walls", walls.as_ref());
        d.added("infill", infill.as_ref());
    }
}

#[derive(Clone, Debug)]
struct PartData {
    name: Name,
    stock: Stock,
    placed_by: PlacedBy,
}

/// A named part of a design, with the way it prints and what its checks allow
///
/// Model it where it goes in the finished object. The functions that start with `with_` give the
/// same part with one more wish. A [`reference`](Self::reference) part is one that nobody prints, such
/// as a motor, and takes only the wishes that say where it goes and what it looks like
#[derive(Clone, Debug)]
pub struct Part(Arc<PartData>);

/// The most cuts through one part
const MOST_SEAMS: usize = 20;

impl Part {
    fn made(name: &str, make: Make) -> Result<Self> {
        Ok(Self(Arc::new(PartData {
            name: Name::new(name)?,
            stock: Stock::printed(Printing {
                make,
                filament: None,
                options: PartOptions::default(),
            }),
            placed_by: PlacedBy::Author,
        })))
    }

    /// A part of the same name, which the same one placed
    fn of(&self, stock: Stock) -> Self {
        Self(Arc::new(PartData {
            stock,
            ..(*self.0).clone()
        }))
    }

    pub(crate) fn placed_by(&self) -> PlacedBy {
        self.0.placed_by
    }

    /// The same in a group that `above` placed
    pub(crate) fn under(&self, above: PlacedBy) -> Self {
        self.with_placed_by(self.placed_by().under(above))
    }

    fn with_placed_by(&self, placed_by: PlacedBy) -> Self {
        Self(Arc::new(PartData {
            placed_by,
            ..(*self.0).clone()
        }))
    }

    /// A part of one body
    pub fn new(name: &str, solid: &Solid) -> Result<Self> {
        let body = Body {
            name: Name::new(name)?,
            solid: solid.clone(),
            filament: None,
            paint: None,
        };
        Self::made(name, Make::Bodies(vec![body]))
    }

    /// A part whose bodies have filaments of their own, such as a sign with letters in another
    /// color
    ///
    /// The bodies print as one object. They may touch, and must not overlap, so cut an inlay out of
    /// the other body
    pub fn of_bodies(name: &str, bodies: Vec<Body>) -> Result<Self> {
        if bodies.is_empty() {
            return Err(Fault::new(
                FaultCode::BadCount,
                name,
                "a part has at least one body",
            ));
        }
        for (i, b) in bodies.iter().enumerate() {
            if bodies[..i].iter().any(|a| a.name == b.name) {
                return Err(Fault::new(
                    FaultCode::NameTaken,
                    name,
                    format!("two of its bodies are called \"{}\"", b.name),
                ));
            }
        }
        Self::made(name, Make::Bodies(bodies))
    }

    /// A part that is cut into pieces, since it is larger than the bed. Without a seam it stays
    /// whole
    ///
    /// The pieces are named `name-1` and so on, and loose pins `name-pin-1`. The design makes them,
    /// as the gaps in the joints depend on its printer. The seams count from the outside in: the
    /// last one goes together first
    pub fn split(name: &str, whole: &Solid, seams: Vec<Seam>) -> Result<Self> {
        if seams.is_empty() {
            return Self::new(name, whole);
        }
        if seams.len() > MOST_SEAMS {
            let reason = format!(
                "a part has at most {MOST_SEAMS} seams, and not {}",
                seams.len()
            );
            return Err(Fault::new(FaultCode::BadCount, name, reason));
        }
        Self::made(
            name,
            Make::Split {
                whole: whole.clone(),
                seams,
                prints: Vec::new(),
            },
        )
    }

    /// The same with another way to print or to be checked. `own` is what [`printed`](Self::printed) gave
    fn with(&self, own: &Printing, change: impl FnOnce(&mut PartOptions)) -> Self {
        let mut own = own.clone();
        change(&mut own.options);
        self.of(Stock::printed(own))
    }

    fn refused(&self, code: FaultCode, reason: impl Into<String>) -> Fault {
        Fault::new(code, format!("part {}", self.name()), reason)
    }

    /// Refuses a limit below zero
    fn limit<Q: Typed>(&self, limit: Q) -> Result<Q> {
        let is_limit = limit.stored() >= 0.0 && limit.stored().is_finite();
        if is_limit {
            Ok(limit)
        } else {
            Err(self.refused(
                FaultCode::OutOfRange,
                format!("{limit} is no limit, as it is below zero"),
            ))
        }
    }

    fn rigid(&self, by: Move) -> Result<Move> {
        if by.is_rigid() {
            return Ok(by);
        }
        let fault = self.refused(
            FaultCode::BadOptions,
            "the way to the bed and to its place may only turn and move",
        );
        Err(fault.hint("mirror or stretch the solid first, with `moved`"))
    }

    /// Turns it from the way it was modeled to the way it prints. Its height does not matter, since
    /// the lowest point always goes to the bed. [`with_bed`](Self::with_bed) names the face that lies
    /// there instead
    pub fn with_print(&self, turn: impl Into<Move>) -> Result<Self> {
        let own = self.printed("print")?;
        let turn = self.rigid(turn.into())?;
        if own.options.bed.is_some() {
            // one that leaves the part as it was modeled asks for nothing
            return if turn == Move::NONE {
                Ok(self.clone())
            } else {
                Err(self.two_ways())
            };
        }
        Ok(self.with(own, |o| o.print = turn))
    }

    /// Turns for the pieces of a split part, in the order of their numbers. Each counts in place of the
    /// common turn or face for the bed, and pieces without one keep that. The last call counts
    ///
    /// Loose pins always print upright. Only the design knows how many pieces there are, so its report
    /// says when there are more turns than that
    pub fn with_prints(&self, turns: Vec<Move>) -> Result<Self> {
        let own = self.printed("prints")?;
        let turns = turns.into_iter().map(|turn| self.rigid(turn));
        let turns: Vec<Move> = turns.collect::<Result<_>>()?;
        let mut own = own.clone();
        match &mut own.make {
            Make::Split { prints, .. } => *prints = turns,
            Make::Bodies(_) if turns.is_empty() => {}
            Make::Bodies(_) => {
                let reason = "only the pieces of a split part have turns of their own";
                let fault = self.refused(FaultCode::BadOptions, reason);
                return Err(fault.hint("turn the whole part with `print`"));
            }
        }
        Ok(self.of(Stock::printed(own)))
    }

    /// Moves it from where it was modeled to its place in the finished object
    pub fn with_place(&self, by: impl Into<Move>) -> Result<Self> {
        Ok(self.carried_to(by.into())?.with_placed_by(PlacedBy::Author))
    }

    /// The same at a place that follows from the one who had placed it before
    pub(crate) fn carried_to(&self, by: Move) -> Result<Self> {
        let by = self.rigid(by)?;
        Ok(match self.stock() {
            Stock::Printed(own) => self.with(own, |o| o.place = by),
            Stock::Reference(own) => self.of(Stock::Reference(Hardware {
                place: by,
                ..own.clone()
            })),
        })
    }

    fn plate(&self, number: usize) -> Result<usize> {
        if (1..=MOST_PLATES).contains(&number) {
            return Ok(number);
        }
        let reason = format!("plates go from 1 to {MOST_PLATES}, and not to {number}");
        Err(self.refused(FaultCode::OutOfRange, reason))
    }

    /// Puts it on a plate, counting from 1, where there is room. Without this, parts go to any plate
    pub fn with_plate(&self, number: usize) -> Result<Self> {
        let own = self.printed("plate")?;
        let berth = Berth::On(self.plate(number)?);
        Ok(self.with(own, |o| {
            o.berth = berth;
            o.spot_dim = None;
        }))
    }

    /// Puts it on a plate with its origin at `spot`, counted from the middle of the bed
    ///
    /// For parts that reach into each other as they print, closer than boxes around them could lie.
    /// [`with_print`](Self::with_print) turns the part around its origin first. The layout never moves
    /// or turns it, and other parts go around the box of it. The report tells when it hangs over the
    /// bed or comes too close to another part. The pieces of a split part have no common spot
    pub fn with_spot(&self, plate: usize, spot: impl Into<Point2>) -> Result<Self> {
        self.with_spot_dim(plate, spot.into())
    }

    /// Position this part on the plate with editable bed coordinates.
    pub fn with_spot_dim(&self, plate: usize, spot: impl Into<DimPoint2>) -> Result<Self> {
        let own = self.printed("spot")?;
        let dim = spot.into();
        dim.tag().unmixed()?;
        let spot = dim.value();
        if matches!(own.make, Make::Split { .. }) {
            let reason = "the pieces of a split part have no common spot";
            let fault = self.refused(FaultCode::BadOptions, reason);
            return Err(fault.hint("give it a plate, or none"));
        }
        if !V2::from(spot).is_in_reach() {
            return Err(self.refused(FaultCode::OutOfRange, "its spot is out of reach"));
        }
        let plate = self.plate(plate)?;
        Ok(self.with(own, |o| {
            o.berth = Berth::At { plate, spot };
            o.spot_dim = (dim.tag() != ScopeTag::Literal).then(|| Box::new(dim));
        }))
    }

    /// Allows more than one separate piece, as in a chain that prints in place. Bodies that lie on
    /// each other are one piece
    pub fn with_pieces(&self, count: usize) -> Result<Self> {
        let own = self.printed("pieces")?;
        if count == 0 {
            return Err(self.refused(FaultCode::BadCount, "a part has at least one piece"));
        }
        Ok(self.with(own, |o| o.pieces = count))
    }

    /// The least gap between those pieces, as a class or a [`Clearance`](crate::Clearance). Without
    /// this it is that of a sliding fit
    ///
    /// Pieces that print together have to come apart, so `Press` is refused, and so is a length that
    /// pieces which touch would pass. [`Design::new`](crate::Design::new) knows the printer, and
    /// refuses a class of which it leaves too little for the filaments of the part
    pub fn with_body_gap(&self, gap: impl Into<Gap>) -> Result<Self> {
        let own = self.printed("body_gap")?;
        let gap = gap.into();
        match gap {
            Gap::Fit(Fit::Press) => {
                let reason =
                    "a press fit has no gap, and pieces that print together have to come apart";
                let fault = self.refused(FaultCode::NoGap, reason);
                return Err(fault.hint("ask for a class with a gap, or for a length"));
            }
            Gap::Fit(_) => {}
            Gap::Exact(gap) => {
                GapLimits::new(gap.gap().in_mm(), 0.0, GAP_WITHIN)
                    .map_err(|e| body_gap_fault(self.name(), e))?;
            }
        }
        Ok(self.with(own, |o| {
            o.body_gap = gap;
            o.explicit_gap = true;
        }))
    }

    /// The least area on the bed, in place of 10 mm²
    pub fn with_least_contact(&self, area: Area) -> Result<Self> {
        let own = self.printed("least_contact")?;
        let area = self.limit(area)?;
        Ok(self.with(own, |o| {
            o.least_contact = area;
            o.explicit_contact = true;
        }))
    }

    /// The largest area that may hang over
    pub fn with_most_overhang(&self, area: Area) -> Result<Self> {
        let own = self.printed("most_overhang")?;
        let area = self.limit(area)?;
        Ok(self.with(own, |o| o.most_overhang = Some(area)))
    }

    /// The farthest that anything may hang out from the walls that carry it. A ledge counts its
    /// width and a bridge half its length
    pub fn with_most_reach(&self, far: Length) -> Result<Self> {
        let own = self.printed("most_reach")?;
        let far = self.limit(far)?;
        Ok(self.with(own, |o| o.most_reach = Some(far)))
    }

    /// How many points and edges may start in the air between steep sides
    pub fn with_most_mid_air(&self, count: usize) -> Result<Self> {
        let own = self.printed("most_mid_air")?;
        Ok(self.with(own, |o| o.most_mid_air = Some(count)))
    }

    /// Sets the minimum width of walls, ribs and strokes before first-layer relief
    ///
    /// Zero skips this check. It samples across the wall in the print position and excludes floor
    /// and roof thickness. A steady taper into air or a tapered rib projecting at most 1 mm from
    /// a wider wall can pass even when its tip is narrower
    pub fn with_least_width(&self, width: Length) -> Result<Self> {
        let own = self.printed("least_width")?;
        let width = self.limit(width)?;
        Ok(self.with(own, |o| o.least_width = Some(width)))
    }

    /// Where the slicer puts supports. Without this, the settings of the slicer decide
    pub fn with_supports(&self, supports: Supports) -> Result<Self> {
        let own = self.printed("supports")?;
        Ok(self.with(own, |o| {
            o.supports = Some(supports);
            o.auto_supports = false;
        }))
    }

    /// Explicitly delegate support placement to the slicer.
    pub fn with_auto_supports(&self) -> Result<Self> {
        let own = self.printed("supports")?;
        Ok(self.with(own, |o| {
            o.supports = None;
            o.auto_supports = true;
        }))
    }

    /// The ring around its first layer. Without this, the settings of the slicer decide
    ///
    /// Refuses a width that no slicer prints
    pub fn with_brim(&self, brim: Brim) -> Result<Self> {
        let own = self.printed("brim")?;
        check_brim(brim).map_err(|e| e.about(format!("part {}, brim", self.name())))?;
        Ok(self.with(own, |o| o.brim = Some(brim)))
    }

    /// How many wall loops it prints with, from 1 to 100. Without this, the settings of the slicer decide
    ///
    /// They are what carries a load, so a hook or a clip that bends needs more than a cover
    pub fn with_walls(&self, count: usize) -> Result<Self> {
        let own = self.printed("walls")?;
        let walls = WallLoops::new(count).map_err(|e| self.about_option("walls", e))?;
        Ok(self.with(own, |o| o.walls = Some(walls)))
    }

    /// How dense its sparse infill is, in whole percent from 0 to 100, such as 40 for 40%. Without
    /// this, the settings of the slicer decide
    pub fn with_infill(&self, percent: usize) -> Result<Self> {
        let own = self.printed("infill")?;
        let infill = Infill::percent(percent).map_err(|e| self.about_option("infill", e))?;
        Ok(self.with(own, |o| o.infill = Some(infill)))
    }

    fn about_option(&self, option: &str, fault: Fault) -> Fault {
        fault.about(format!("part {}, {option}", self.name()))
    }

    /// The wall loops that it asks for. None leaves them to the slicer
    pub fn walls(&self) -> Option<WallLoops> {
        match self.stock() {
            Stock::Printed(own) => own.options.walls,
            Stock::Reference(_) => None,
        }
    }

    /// The infill that it asks for. None leaves it to the slicer
    pub fn infill(&self) -> Option<Infill> {
        match self.stock() {
            Stock::Printed(own) => own.options.infill,
            Stock::Reference(_) => None,
        }
    }

    /// Narrows its first layer, which a printer squeezes wider than the rest. Without this it prints as
    /// modeled
    ///
    /// Fits, contact, sizes and files are those of the narrowed part. The step itself is no overhang.
    /// Of a split part it narrows the pieces, and not the loose pins. A part with a place that is too
    /// narrow for it does not hold, and the report says where. `By` zero is the same as none
    pub fn with_relief(&self, relief: Relief) -> Result<Self> {
        let own = self.printed("relief")?;
        check_relief(relief).map_err(|e| e.about(format!("part {}, relief", self.name())))?;
        // nothing to take is no relief, so the design and its files stay the same
        let is_none = matches!(relief, Relief::By(width) if width == Length::ZERO);
        Ok(self.with(own, |o| o.relief = (!is_none).then_some(relief)))
    }

    /// The filament of the bodies that have none of their own. The last call counts
    pub fn with_filament(&self, filament: &Filament) -> Result<Self> {
        let own = self.printed("filament")?;
        Ok(self.of(Stock::printed(Printing {
            filament: Some(filament.clone()),
            ..own.clone()
        })))
    }

    /// Its name
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// The box around the modeled bodies before placement, splitting or relief
    pub fn bounds(&self) -> Bounds3 {
        self.bodies()
            .into_iter()
            .map(|body| body.solid().bounds())
            .reduce(|a, b| Bounds3(a.0.join(b.0)))
            .expect("each part has a body")
    }

    /// Sum of modeled facet volumes before print preparation, counting each body once
    pub fn volume(&self) -> Volume {
        self.bodies().iter().map(|body| body.solid().volume()).sum()
    }

    /// Largest axis separation of the assembled bounding boxes, zero when they meet
    pub fn box_gap(&self, other: &Self) -> Result<Length> {
        let placed = |part: &Self| bounds_of(&part.bodies(), part.place());
        let gap = crate::checks::box_gap(placed(self)?.0, placed(other)?.0);
        Ok(Length::mm(gap.max(0.0)))
    }

    /// Its bodies as modeled, with the filaments that they print with. A part with seams is one body
    /// here
    pub fn bodies(&self) -> Vec<Body> {
        let own = match self.stock() {
            Stock::Printed(own) => own,
            Stock::Reference(own) => return own.bodies.clone(),
        };
        let filament = &own.filament;
        match &own.make {
            Make::Bodies(bodies) => {
                let chosen = |b: &Body| Body {
                    filament: b.filament.as_ref().or(filament.as_ref()).cloned(),
                    ..b.clone()
                };
                bodies.iter().map(chosen).collect()
            }
            Make::Split { whole, .. } => vec![Body::plain(
                self.name().clone(),
                whole.clone(),
                filament.clone(),
            )],
        }
    }

    /// The scope behind the sizes of all its bodies
    pub(crate) fn tag(&self) -> ScopeTag {
        let bodies = self.bodies();
        let tag = ScopeTag::all(bodies.iter().map(|body| body.solid().recipe().tag()));
        match self.stock() {
            Stock::Printed(own) => tag.with(
                own.options
                    .spot_dim
                    .as_deref()
                    .map_or(ScopeTag::Literal, DimPoint2::tag),
            ),
            Stock::Reference(_) => tag,
        }
    }

    pub(crate) fn digest_checks(&self, d: &mut Digester) {
        self.name().digest_into(d);
        d.text(self.role().as_str());
        if let Stock::Printed(own) = self.stock() {
            own.options.digest_into(d);
            if let Make::Split { seams, prints, .. } = &own.make {
                d.text("split");
                d.all(&[seams, prints]);
            }
        }
        let bodies = self.bodies();
        d.count(bodies.len());
        for body in bodies {
            d.all(&[&body.name, &body.filament]);
            body.paint.is_some().digest_into(d);
            if let Some(paint) = &body.paint {
                paint.digest_checks(&body.solid, d);
            }
        }
    }

    /// The union of the named bodies at the part placement, before splitting for print.
    pub fn placed_solid(&self) -> Result<Solid> {
        Ok(self.placed_result(self.placed_whole()?))
    }

    /// Nominal loose pins in part coordinates, in the order used by [Self::pin].
    /// Each pin retains its seam frame and center found during splitting.
    pub fn loose_pins(&self, printer: &Printer) -> Result<Vec<Solid>> {
        Ok(self
            .pieces(printer)?
            .pieces
            .into_iter()
            .filter(|piece| matches!(piece.item.which(), crate::item::Which::Pin(_)))
            .map(|piece| piece.nominal[0].solid().clone())
            .collect())
    }

    pub(crate) fn placed_result(&self, output: impl Into<Arc<feruscad_kernel::Solid>>) -> Solid {
        let bodies = self.bodies();
        Transform::Part
            .on(bodies[0].solid(), bodies[1..].iter().map(Body::solid))
            .with(&self.place())
            .finish(output)
            .joinery(
                crate::parametric::JoineryRecipe::Part {
                    part: self.name().clone(),
                    bodies: bodies.iter().map(|b| b.name().clone()).collect(),
                    place: self.place().0,
                },
                &bodies.iter().map(Body::solid).collect::<Vec<_>>(),
            )
    }

    /// The cuts through it, if it is split
    pub fn seams(&self) -> &[Seam] {
        self.cut().map_or(&[], |whole| whole.seams)
    }

    /// What there is to cut, or None for a part that stays whole
    pub(crate) fn cut(&self) -> Option<Whole<'_>> {
        let Stock::Printed(own) = self.stock() else {
            return None;
        };
        let Printing {
            make:
                Make::Split {
                    whole,
                    seams,
                    prints,
                },
            filament,
            options,
        } = &**own
        else {
            return None;
        };
        Some(Whole {
            name: self.name(),
            solid: whole,
            filament: filament.as_ref(),
            seams,
            options,
            prints,
        })
    }

    /// The way from where it was modeled to its place in the finished object
    pub(crate) fn place(&self) -> Move {
        match self.stock() {
            Stock::Printed(own) => own.options.place,
            Stock::Reference(own) => own.place,
        }
    }

    /// What it is, with all that only a part of its role has
    pub(crate) fn stock(&self) -> &Stock {
        &self.0.stock
    }
}

impl Digested for Part {
    fn digest_into(&self, d: &mut Digester) {
        let PartData {
            name,
            stock,
            placed_by: _,
        } = &*self.0;
        name.digest_into(d);
        let Printing {
            make,
            filament,
            options,
        } = match stock {
            Stock::Printed(own) => &**own,
            Stock::Reference(own) => return own.digest_into(d),
        };
        match make {
            // with the filaments that they print with, as it says nothing more who chose them
            Make::Bodies(_) => {
                d.text("bodies");
                self.bodies().digest_into(d);
            }
            Make::Split {
                whole,
                seams,
                prints,
            } => {
                d.text("split");
                d.all(&[whole, seams, filament]);
                // a part without them is written as it always was
                if !prints.is_empty() {
                    d.text("prints");
                    prints.digest_into(d);
                }
            }
        }
        options.digest_into(d);
    }
}

/// The box around some bodies together, after a turn
pub(crate) fn bounds_of(bodies: &[Body], turn: Move) -> Result<Bounds3> {
    let boxes = bodies.iter().map(|b| Ok(b.solid.moved(turn)?.bounds()));
    let joined = boxes.reduce(|a: Result<Bounds3>, b| Ok(Bounds3(a?.0.join(b?.0))));
    joined.unwrap_or_else(|| {
        Err(Fault::new(
            FaultCode::BadCount,
            "part",
            "a part has at least one body",
        ))
    })
}
