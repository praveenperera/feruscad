//! Worst-case printed catch overlap erosion and 2D contact line-of-action checks.

use std::fmt;

use feruscad_kernel::{REACH, trig};
use feruscad_units::{Angle, Length, Positive};

use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::name::Name;
use crate::part::Part;
use crate::place::Direction;
use crate::point::Point2;
use crate::printer::Printer;
use crate::report::{Answer, AnswerKey, Basis, Detail, Limits, ReportValue, Subject, Verdict};
use crate::require::Requirement;
use crate::text::{plain, tidy};

const GEOM_EPS: f64 = 1e-9;

/// A validated unit direction in the 2D latch bend plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneDirection {
    x: f64,
    y: f64,
}

impl PlaneDirection {
    /// Normalize a non-zero finite 2D vector `(x, y)` into a unit direction.
    pub fn new(x: f64, y: f64) -> Result<Self> {
        if !x.is_finite() || !y.is_finite() {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "latch catch direction",
                "direction components must be finite",
            ));
        }
        let len = trig::hypot(x, y);
        if !(len > 1e-12 && len.is_finite()) {
            return Err(Fault::new(
                FaultCode::Degenerate,
                "latch catch direction",
                "direction vector must be non-zero",
            ));
        }
        Ok(Self {
            x: x / len + 0.0,
            y: y / len + 0.0,
        })
    }

    /// Convert a 3D [`Direction`] lying in the XY bend plane (`z == 0`) into a 2D direction.
    pub fn from_xy(way: Direction) -> Result<Self> {
        if way.z().abs() > 1e-6 {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "latch catch direction",
                "direction must lie in the 2D XY bend plane (z = 0)",
            )
            .hint("use an XY direction such as X, Y, -Y, or X.turned(-15deg, around: Z)?"));
        }
        Self::new(way.x(), way.y())
    }

    /// Unit X component.
    pub const fn x(self) -> f64 {
        self.x
    }

    /// Unit Y component.
    pub const fn y(self) -> f64 {
        self.y
    }
}

impl Digested for PlaneDirection {
    fn digest_into(&self, d: &mut Digester) {
        let Self { x, y } = *self;
        d.number(x);
        d.number(y);
    }
}

/// Sense of rotation about the cantilever root that opens the latch arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningSense {
    /// Counterclockwise rotation about the root opens the latch (`+1`).
    Ccw,
    /// Clockwise rotation about the root opens the latch (`-1`).
    Cw,
}

impl OpeningSense {
    /// Signed orientation factor matching standard 2D cross product `r_x * v_y - r_y * v_x`.
    pub const fn sign(self) -> f64 {
        match self {
            Self::Ccw => 1.0,
            Self::Cw => -1.0,
        }
    }

    /// Stable name in reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ccw => "ccw",
            Self::Cw => "cw",
        }
    }
}

impl fmt::Display for OpeningSense {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Digested for OpeningSense {
    fn digest_into(&self, d: &mut Digester) {
        d.text(self.as_str());
    }
}

/// Printed corner rounding allowance subtracted from nominal catch overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NozzleAllowance {
    /// Use half of the active printer's configured nozzle diameter (`printer.nozzle() / 2`).
    FromPrinter,
    /// Use an explicit non-negative corner rounding radius. Zero raises a warning.
    Explicit(Length),
}

impl NozzleAllowance {
    /// Validate an explicit non-negative corner rounding radius.
    pub fn explicit(radius: Length) -> Result<Self> {
        Ok(Self::Explicit(parse_non_negative(
            "latch catch nozzle_radius",
            radius,
        )?))
    }

    fn resolve(self, printer: &Printer) -> (Length, bool) {
        match self {
            Self::FromPrinter => (Length::mm(printer.nozzle().in_mm() * 0.5), true),
            Self::Explicit(radius) => (radius, false),
        }
    }
}

impl Digested for NozzleAllowance {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::FromPrinter => d.text("from printer"),
            Self::Explicit(radius) => {
                d.text("explicit");
                radius.digest_into(d);
            }
        }
    }
}

/// Validated inputs for worst-case printed catch overlap erosion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatchOverlap {
    nominal_overlap: Positive<Length>,
    play: Length,
    nozzle_radius: NozzleAllowance,
    wear: Length,
    min_effective: Length,
}

impl CatchOverlap {
    /// Create an overlap erosion check with positive `nominal_overlap` and non-negative `play`.
    ///
    /// Defaults `nozzle_radius` to half the printer nozzle diameter, `wear` to `0mm`, and
    /// `min_effective` to `0mm` (requiring strictly positive effective overlap).
    pub fn new(nominal_overlap: Length, play: Length) -> Result<Self> {
        let nominal_overlap = parse_positive("latch catch nominal_overlap", nominal_overlap)?;
        let play = parse_non_negative("latch catch play", play)?;
        Ok(Self {
            nominal_overlap,
            play,
            nozzle_radius: NozzleAllowance::FromPrinter,
            wear: Length::ZERO,
            min_effective: Length::ZERO,
        })
    }

    /// Override the printed corner rounding radius (`>= 0`). Explicit `0mm` emits a warning.
    pub fn with_nozzle_radius(mut self, radius: Length) -> Result<Self> {
        self.nozzle_radius = NozzleAllowance::explicit(radius)?;
        Ok(self)
    }

    /// Add a non-negative surface wear and cycling allowance (`>= 0`).
    pub fn with_wear(mut self, wear: Length) -> Result<Self> {
        self.wear = parse_non_negative("latch catch wear", wear)?;
        Ok(self)
    }

    /// Set the minimum required remaining effective catch overlap (`>= 0`).
    pub fn with_min_effective(mut self, min_effective: Length) -> Result<Self> {
        self.min_effective = parse_non_negative("latch catch min_effective", min_effective)?;
        Ok(self)
    }

    /// Nominal CAD catch overlap.
    pub fn nominal_overlap(&self) -> Length {
        self.nominal_overlap.get()
    }

    /// Worst-case radial/lateral assembly play.
    pub const fn play(&self) -> Length {
        self.play
    }

    /// Configured nozzle corner rounding allowance.
    pub const fn nozzle_allowance(&self) -> NozzleAllowance {
        self.nozzle_radius
    }

    /// Surface wear / cycling allowance.
    pub const fn wear(&self) -> Length {
        self.wear
    }

    /// Minimum required remaining effective catch overlap.
    pub const fn min_effective(&self) -> Length {
        self.min_effective
    }

    /// Evaluate worst-case effective catch overlap against `printer`.
    pub fn evaluate(&self, printer: &Printer) -> OverlapReport {
        let nominal = self.nominal_overlap.get();
        let (nozzle_radius, nozzle_from_printer) = self.nozzle_radius.resolve(printer);
        let raw_effective =
            nominal.in_mm() - self.play.in_mm() - nozzle_radius.in_mm() - self.wear.in_mm();
        let effective_mm = tidy(raw_effective);
        let min_mm = tidy(self.min_effective.in_mm());
        let thin_mm = tidy(if nozzle_radius.in_mm() > 0.0 {
            nozzle_radius.in_mm() * 2.0
        } else {
            printer.nozzle().in_mm()
        });

        let (status, shortfall_mm) = if effective_mm <= 0.0 || effective_mm < min_mm {
            let shortfall = (min_mm - effective_mm).max(0.0);
            (OverlapStatus::Insufficient, tidy(shortfall))
        } else if effective_mm < thin_mm {
            (OverlapStatus::Thin, 0.0)
        } else {
            (OverlapStatus::Sufficient, 0.0)
        };

        OverlapReport {
            nominal_overlap: nominal,
            play: self.play,
            nozzle_radius,
            nozzle_from_printer,
            wear: self.wear,
            effective_overlap: Length::mm(effective_mm),
            min_effective: self.min_effective,
            thin_threshold: Length::mm(thin_mm),
            shortfall: Length::mm(shortfall_mm),
            status,
        }
    }
}

impl Digested for CatchOverlap {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            nominal_overlap,
            play,
            nozzle_radius,
            wear,
            min_effective,
        } = self;
        d.all(&[nominal_overlap, play, nozzle_radius, wear, min_effective]);
    }
}

/// Classification of remaining effective catch overlap after worst-case erosion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlapStatus {
    /// Positive effective overlap meeting `min_effective` and at least one nozzle width.
    Sufficient,
    /// Positive effective overlap meeting `min_effective`, but thinner than one nozzle width.
    Thin,
    /// Effective overlap is non-positive (`<= 0`) or below `min_effective`.
    Insufficient,
}

impl OverlapStatus {
    /// Stable name in reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sufficient => "sufficient",
            Self::Thin => "thin",
            Self::Insufficient => "insufficient",
        }
    }
}

/// Component breakdown of worst-case catch overlap erosion.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlapReport {
    /// Nominal CAD catch overlap.
    pub nominal_overlap: Length,
    /// Worst-case radial/lateral assembly play subtracted.
    pub play: Length,
    /// Printed corner rounding radius subtracted.
    pub nozzle_radius: Length,
    /// Whether `nozzle_radius` was derived from the printer nozzle diameter.
    pub nozzle_from_printer: bool,
    /// Surface wear / cycling allowance subtracted.
    pub wear: Length,
    /// Remaining effective overlap `nominal - play - nozzle_radius - wear`.
    pub effective_overlap: Length,
    /// Required minimum effective overlap (`0mm` means strictly positive required).
    pub min_effective: Length,
    /// One nozzle width threshold below which positive overlap triggers a warning.
    pub thin_threshold: Length,
    /// Amount below `min_effective` (or `-effective_overlap` when negative), zero when holding.
    pub shortfall: Length,
    /// Resulting overlap classification.
    pub status: OverlapStatus,
}

impl OverlapReport {
    /// Verdict for the overlap erosion check alone.
    pub const fn verdict(&self) -> Verdict {
        match self.status {
            OverlapStatus::Sufficient | OverlapStatus::Thin => Verdict::Holds(Basis::Bounded),
            OverlapStatus::Insufficient => Verdict::Fails(Basis::Bounded),
        }
    }
}

/// Validated 2D bend-plane geometry for a latch contact line-of-action check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatchContact {
    root: Point2,
    contact: Point2,
    contact_normal: PlaneDirection,
    open_direction: Option<PlaneDirection>,
    opening_sense: OpeningSense,
    friction: f64,
}

impl CatchContact {
    /// Define a latch contact in the 2D bend plane from `root` pivot to `contact` point.
    ///
    /// `contact_normal` is the reaction force direction exerted ON the latch tooth by the mating
    /// part under the holding/pull-out load. `open_direction` is the outward deflection direction
    /// at the contact point that opens the latch; its cross product with `(contact - root)` fixes
    /// the unambiguous [`OpeningSense`] about `root`.
    pub fn new(
        root: Point2,
        contact: Point2,
        contact_normal: [f64; 2],
        open_direction: [f64; 2],
    ) -> Result<Self> {
        let root = parse_point2("latch catch root", root)?;
        let contact = parse_point2("latch catch contact", contact)?;
        let lever_x = contact.x.in_mm() - root.x.in_mm();
        let lever_y = contact.y.in_mm() - root.y.in_mm();
        let lever_len = trig::hypot(lever_x, lever_y);
        if !(lever_len > GEOM_EPS && lever_len.is_finite()) {
            return Err(Fault::new(
                FaultCode::Degenerate,
                "latch catch contact",
                "contact point must be separated from the cantilever root pivot",
            ));
        }
        let contact_normal = PlaneDirection::new(contact_normal[0], contact_normal[1])?;
        let open_dir = PlaneDirection::new(open_direction[0], open_direction[1])?;
        let open_cross = lever_x * open_dir.y - lever_y * open_dir.x;
        if open_cross.abs() <= GEOM_EPS * lever_len {
            return Err(Fault::new(
                FaultCode::ParallelDirections,
                "latch catch open_direction",
                "open_direction passes radially through the root pivot and defines no bending opening sense",
            )
            .hint("pass a direction with a non-zero tangential opening component about the root"));
        }
        let opening_sense = if open_cross > 0.0 {
            OpeningSense::Ccw
        } else {
            OpeningSense::Cw
        };
        Ok(Self {
            root,
            contact,
            contact_normal,
            open_direction: Some(open_dir),
            opening_sense,
            friction: 0.0,
        })
    }

    /// Define a latch contact using the relative lever vector `contact_from_root` from root `(0, 0)`.
    pub fn from_lever(
        contact_from_root: Point2,
        contact_normal: [f64; 2],
        open_direction: [f64; 2],
    ) -> Result<Self> {
        Self::new(
            Point2::ORIGIN,
            contact_from_root,
            contact_normal,
            open_direction,
        )
    }

    /// Define a latch contact using an explicit [`OpeningSense`] about `root`.
    pub fn with_sense(
        root: Point2,
        contact: Point2,
        contact_normal: [f64; 2],
        opening_sense: OpeningSense,
    ) -> Result<Self> {
        let root = parse_point2("latch catch root", root)?;
        let contact = parse_point2("latch catch contact", contact)?;
        let lever_len = trig::hypot(
            contact.x.in_mm() - root.x.in_mm(),
            contact.y.in_mm() - root.y.in_mm(),
        );
        if !(lever_len > GEOM_EPS && lever_len.is_finite()) {
            return Err(Fault::new(
                FaultCode::Degenerate,
                "latch catch contact",
                "contact point must be separated from the cantilever root pivot",
            ));
        }
        let contact_normal = PlaneDirection::new(contact_normal[0], contact_normal[1])?;
        Ok(Self {
            root,
            contact,
            contact_normal,
            open_direction: None,
            opening_sense,
            friction: 0.0,
        })
    }

    /// Set the static friction coefficient `mu >= 0` at the catch interface. Defaults to `0.0`.
    pub fn with_friction(mut self, mu: f64) -> Result<Self> {
        if !mu.is_finite() || mu < 0.0 {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                "latch catch friction",
                "friction coefficient must be finite and >= 0",
            ));
        }
        self.friction = mu + 0.0;
        Ok(self)
    }

    /// Root pivot position in the 2D bend plane.
    pub const fn root(&self) -> Point2 {
        self.root
    }

    /// Contact point position in the 2D bend plane.
    pub const fn contact(&self) -> Point2 {
        self.contact
    }

    /// Lever vector `contact - root`.
    pub fn lever(&self) -> Point2 {
        self.contact - self.root
    }

    /// Unit normal of the reaction force exerted ON the latch tooth by the mating part.
    pub const fn contact_normal(&self) -> PlaneDirection {
        self.contact_normal
    }

    /// Unit outward opening direction at the contact point, if supplied.
    pub const fn open_direction(&self) -> Option<PlaneDirection> {
        self.open_direction
    }

    /// Rotation sense about the root that opens the latch.
    pub const fn opening_sense(&self) -> OpeningSense {
        self.opening_sense
    }

    /// Declared static friction coefficient `mu >= 0`.
    pub const fn friction(&self) -> f64 {
        self.friction
    }

    /// Evaluate the 2D rigid-body line-of-action opening moment and friction cone regime.
    pub fn evaluate(&self) -> ContactReport {
        let rx = self.contact.x.in_mm() - self.root.x.in_mm();
        let ry = self.contact.y.in_mm() - self.root.y.in_mm();
        let lever_len = trig::hypot(rx, ry);
        let nx = self.contact_normal.x;
        let ny = self.contact_normal.y;

        let s = self.opening_sense.sign();
        let d0 = s * (rx * ny - ry * nx);
        let radial = rx * nx + ry * ny;
        let abs_p = radial.abs();
        let loa_deg = trig::atan2(d0, abs_p).to_degrees();
        let friction_deg = trig::atan(self.friction).to_degrees();

        let (action, verdict, warning) = if d0 < -GEOM_EPS {
            (
                ContactAction::SelfWedging {
                    closing_lever_arm: Length::mm(-d0),
                    is_neutral: false,
                },
                Verdict::Holds(Basis::Bounded),
                None,
            )
        } else if d0 <= GEOM_EPS {
            (
                ContactAction::SelfWedging {
                    closing_lever_arm: Length::ZERO,
                    is_neutral: true,
                },
                Verdict::Holds(Basis::Bounded),
                Some(
                    "contact line of action passes through the root pivot (zero closing margin); \
                     add an undercut so holding load pulls the latch closed"
                        .into(),
                ),
            )
        } else {
            let friction_capacity = self.friction * abs_p;
            let req_mu = (abs_p > GEOM_EPS).then_some(d0 / abs_p);
            if self.friction > 0.0 && abs_p > GEOM_EPS && d0 <= friction_capacity + GEOM_EPS {
                let required_friction = d0 / abs_p;
                let friction_margin = (self.friction - required_friction).max(0.0);
                let note = format!(
                    "contact retention relies on friction (requires mu >= {}, declared mu = {}); \
                     frictionless line of action opens with {}mm lever arm ({}deg) — undercut by \
                     >{}deg or shift root by >{}mm for geometric self-wedging",
                    plain(required_friction),
                    plain(self.friction),
                    plain(d0),
                    plain(loa_deg),
                    plain(loa_deg),
                    plain(d0),
                );
                (
                    ContactAction::FrictionDependent {
                        frictionless_opening_arm: Length::mm(d0),
                        required_friction,
                        friction_margin,
                    },
                    Verdict::Holds(Basis::Bounded),
                    Some(note),
                )
            } else {
                let net_opening_arm = Length::mm((d0 - friction_capacity).max(0.0));
                (
                    ContactAction::OpensUnderLoad {
                        frictionless_opening_arm: Length::mm(d0),
                        net_opening_arm,
                        required_friction: req_mu,
                        required_undercut: Angle::degrees(loa_deg),
                        required_root_shift: Length::mm(d0),
                    },
                    Verdict::Fails(Basis::Bounded),
                    None,
                )
            }
        };

        ContactReport {
            root: self.root,
            contact: self.contact,
            lever: Point2::new(Length::mm(rx), Length::mm(ry)),
            lever_length: Length::mm(lever_len),
            contact_normal: self.contact_normal,
            opening_sense: self.opening_sense,
            frictionless_lever_arm: Length::mm(d0 + 0.0),
            radial_projection: Length::mm(radial + 0.0),
            line_of_action_angle: Angle::degrees(loa_deg + 0.0),
            friction: self.friction,
            friction_angle: Angle::degrees(friction_deg + 0.0),
            action,
            verdict,
            warning,
        }
    }
}

impl Digested for CatchContact {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            root,
            contact,
            contact_normal,
            open_direction,
            opening_sense,
            friction,
        } = self;
        d.all(&[
            &root.x,
            &root.y,
            &contact.x,
            &contact.y,
            contact_normal,
            open_direction,
            opening_sense,
        ]);
        d.number(*friction);
    }
}

/// Physical regime of the contact reaction force line of action about the root pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContactAction {
    /// Even at `mu = 0`, the contact reaction produces a closing (or neutral) moment about the root.
    SelfWedging {
        /// Positive closing lever arm magnitude (`-frictionless_lever_arm >= 0`).
        closing_lever_arm: Length,
        /// True when the line of action passes directly through the root pivot (`0mm` margin).
        is_neutral: bool,
    },
    /// Frictionless load induces an opening moment, but the declared friction cone spans past the root.
    FrictionDependent {
        /// Frictionless outward-opening lever arm (`> 0`).
        frictionless_opening_arm: Length,
        /// Minimum coefficient of friction required to keep the latch from opening.
        required_friction: f64,
        /// Declared friction minus required friction (`>= 0`).
        friction_margin: f64,
    },
    /// Even with declared friction, the holding load induces a net outward-opening moment.
    OpensUnderLoad {
        /// Frictionless outward-opening lever arm (`> 0`).
        frictionless_opening_arm: Length,
        /// Net unresisted outward-opening lever arm after friction (`> 0`).
        net_opening_arm: Length,
        /// Minimum friction that would prevent opening, or `None` when tangent passes through root.
        required_friction: Option<f64>,
        /// Minimum undercut angle toward closing to move the line of action onto the root.
        required_undercut: Angle,
        /// Minimum perpendicular root shift to reach the line of action.
        required_root_shift: Length,
    },
}

impl ContactAction {
    /// Stable regime name in reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SelfWedging { .. } => "self-wedging",
            Self::FrictionDependent { .. } => "friction-dependent",
            Self::OpensUnderLoad { .. } => "opens-under-load",
        }
    }
}

/// Evaluated 2D contact line-of-action opening-moment report.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactReport {
    /// Root pivot position in the 2D bend plane.
    pub root: Point2,
    /// Contact point position in the 2D bend plane.
    pub contact: Point2,
    /// Lever vector `contact - root`.
    pub lever: Point2,
    /// Distance from root pivot to contact point.
    pub lever_length: Length,
    /// Unit normal of the reaction force exerted ON the latch tooth.
    pub contact_normal: PlaneDirection,
    /// Rotation sense about root that opens the latch.
    pub opening_sense: OpeningSense,
    /// Signed frictionless opening lever arm `s * (r x n)`: positive opens, negative closes.
    pub frictionless_lever_arm: Length,
    /// Radial projection `r . n`.
    pub radial_projection: Length,
    /// Signed angle `atan2(d_0, |r . n|)`: positive is on the opening side, negative is undercut.
    pub line_of_action_angle: Angle,
    /// Declared static friction coefficient `mu >= 0`.
    pub friction: f64,
    /// Friction cone half-angle `atan(mu)`.
    pub friction_angle: Angle,
    /// Classified physical regime.
    pub action: ContactAction,
    /// Verdict for the contact line-of-action check alone.
    pub verdict: Verdict,
    /// Warning note when holding relies on friction or has zero closing margin.
    pub warning: Option<String>,
}

/// Requirement checking worst-case printed catch overlap erosion and optional contact line of action.
#[derive(Clone, Debug, PartialEq)]
pub struct LatchCatch {
    pub(crate) part: Name,
    label: Option<Name>,
    overlap: CatchOverlap,
    contact: Option<CatchContact>,
}

impl LatchCatch {
    /// Create a latch catch requirement on `part` from validated overlap erosion inputs.
    pub fn new(part: &Part, overlap: CatchOverlap) -> Self {
        Self {
            part: part.name().clone(),
            label: None,
            overlap,
            contact: None,
        }
    }

    /// Attach a 2D contact line-of-action opening-moment check to this catch requirement.
    #[must_use]
    pub fn with_contact(mut self, contact: CatchContact) -> Self {
        self.contact = Some(contact);
        self
    }

    /// Label this catch so multiple latches on one part produce distinct answer IDs.
    pub fn with_label(mut self, label: &str) -> Result<Self> {
        self.label = Some(Name::new(label)?);
        Ok(self)
    }

    /// Part name this requirement belongs to.
    pub fn part(&self) -> &Name {
        &self.part
    }

    /// Optional catch label.
    pub fn label(&self) -> Option<&Name> {
        self.label.as_ref()
    }

    /// Overlap erosion parameters.
    pub const fn overlap(&self) -> &CatchOverlap {
        &self.overlap
    }

    /// Optional 2D contact line-of-action parameters.
    pub const fn contact(&self) -> Option<&CatchContact> {
        self.contact.as_ref()
    }

    /// Evaluate overlap erosion and optional contact line of action against `printer`.
    pub fn evaluate(&self, printer: &Printer) -> LatchCatchReport {
        let overlap = self.overlap.evaluate(printer);
        let contact = self.contact.as_ref().map(CatchContact::evaluate);

        let mut warnings = Vec::new();
        if overlap.nozzle_radius.in_mm() == 0.0 {
            warnings.push(
                "nozzle_radius is explicitly 0mm; printed catch corners round by roughly half the \
                 nozzle diameter unless compensated or post-machined"
                    .into(),
            );
        }
        if overlap.status == OverlapStatus::Thin {
            warnings.push(format!(
                "effective catch overlap {} is thin (below one nozzle width {})",
                overlap.effective_overlap, overlap.thin_threshold
            ));
        }
        if let Some(ref c) = contact
            && let Some(ref note) = c.warning
        {
            warnings.push(note.clone());
        }

        let fails = overlap.verdict() == Verdict::Fails(Basis::Bounded)
            || contact
                .as_ref()
                .is_some_and(|c| c.verdict == Verdict::Fails(Basis::Bounded));
        let verdict = if fails {
            Verdict::Fails(Basis::Bounded)
        } else {
            Verdict::Holds(Basis::Bounded)
        };

        LatchCatchReport {
            overlap,
            contact,
            verdict,
            warnings,
        }
    }

    pub(crate) fn key(&self) -> AnswerKey {
        AnswerKey {
            subject: Subject::LatchCatch,
            parts: vec![self.part.clone()],
            detail: self.label.clone().map(Detail::Catch),
        }
    }

    pub(crate) fn answer(&self, printer: &Printer) -> Answer {
        let report = self.evaluate(printer);
        let ov = &report.overlap;
        let nozzle_origin = if ov.nozzle_from_printer {
            " (printer/2)"
        } else {
            ""
        };
        let mut text = format!(
            "effective catch overlap (nominal {} - play {} - nozzle_radius {}{} - wear {})",
            ov.nominal_overlap, ov.play, ov.nozzle_radius, nozzle_origin, ov.wear
        );
        match ov.status {
            OverlapStatus::Insufficient => {
                if ov.min_effective > Length::ZERO {
                    text += &format!(
                        "; shortfall {} below required minimum {}",
                        ov.shortfall, ov.min_effective
                    );
                } else {
                    text += &format!(
                        "; catch overlap is eroded (shortfall {}, must be > 0mm)",
                        ov.shortfall
                    );
                }
            }
            OverlapStatus::Thin => {
                text += &format!("; thin (below one nozzle width {})", ov.thin_threshold);
            }
            OverlapStatus::Sufficient => {}
        }

        if let Some(ref c) = report.contact {
            text += "; ";
            match c.action {
                ContactAction::SelfWedging {
                    closing_lever_arm,
                    is_neutral: false,
                } => {
                    text += &format!(
                        "contact self-wedging ({}, closing lever arm {}mm, angle {}deg)",
                        c.opening_sense,
                        plain(closing_lever_arm.in_mm()),
                        plain(c.line_of_action_angle.in_degrees()),
                    );
                }
                ContactAction::SelfWedging {
                    is_neutral: true, ..
                } => {
                    text += &format!(
                        "contact neutral through root pivot ({}, 0mm closing margin)",
                        c.opening_sense,
                    );
                }
                ContactAction::FrictionDependent {
                    frictionless_opening_arm,
                    required_friction,
                    ..
                } => {
                    text += &format!(
                        "contact friction-dependent ({}, frictionless opening arm +{}mm, requires mu >= {} vs declared mu = {})",
                        c.opening_sense,
                        plain(frictionless_opening_arm.in_mm()),
                        plain(required_friction),
                        plain(c.friction),
                    );
                }
                ContactAction::OpensUnderLoad {
                    frictionless_opening_arm,
                    net_opening_arm,
                    required_friction,
                    required_undercut,
                    required_root_shift,
                } => {
                    let mu_part = match required_friction {
                        Some(req) => format!(", or mu >= {}", plain(req)),
                        None => ", tangential friction cannot resist".into(),
                    };
                    text += &format!(
                        "contact opens under load ({}, frictionless opening arm +{}mm, net +{}mm at mu = {}; undercut by >{}deg or shift root by >{}mm{})",
                        c.opening_sense,
                        plain(frictionless_opening_arm.in_mm()),
                        plain(net_opening_arm.in_mm()),
                        plain(c.friction),
                        plain(required_undercut.in_degrees()),
                        plain(required_root_shift.in_mm()),
                        mu_part,
                    );
                }
            }
        }

        if !report.warnings.is_empty() {
            text += &format!("; warning: {}", report.warnings.join("; "));
        }

        let limits = (ov.min_effective > Length::ZERO)
            .then(|| Limits::AtLeast(Length::mm(tidy(ov.min_effective.in_mm())).into()));

        let mut assumptions = vec![
            "worst-case overlap erosion assumes additive assembly play, nozzle corner rounding, and wear"
                .into(),
        ];
        if report.contact.is_some() {
            assumptions.push(
                "2D rigid-body line-of-action statics about the declared cantilever root pivot; \
                 out-of-plane loads, arm twist, and polymer creep are not modeled"
                    .into(),
            );
        }

        let is_warning = !report.warnings.is_empty();
        let verdict = report.verdict;
        let measured = Some(Length::mm(tidy(ov.effective_overlap.in_mm())).into());

        self.key().apply(Answer {
            is_warning,
            measured,
            limits,
            assumptions,
            latch_catch: Some(Box::new(report)),
            ..Answer::new(Subject::LatchCatch, verdict, text)
        })
    }
}

impl From<LatchCatch> for Requirement {
    fn from(catch: LatchCatch) -> Self {
        Self::of_latch_catch(catch)
    }
}

impl Digested for LatchCatch {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            part,
            label,
            overlap,
            contact,
        } = self;
        d.all(&[part, label, overlap, contact]);
    }
}

/// Combined report for worst-case catch overlap erosion and optional contact line of action.
#[derive(Clone, Debug, PartialEq)]
pub struct LatchCatchReport {
    /// Overlap erosion component breakdown.
    pub overlap: OverlapReport,
    /// Optional 2D contact line-of-action evaluation.
    pub contact: Option<ContactReport>,
    /// Combined verdict (`Fails` if either overlap or contact fails).
    pub verdict: Verdict,
    /// All active warnings (zero nozzle radius, thin overlap, friction-dependent or neutral contact).
    pub warnings: Vec<String>,
}

impl<'a> From<&'a LatchCatchReport> for ReportValue<'a> {
    fn from(r: &'a LatchCatchReport) -> Self {
        let ov = &r.overlap;
        let mm = |length: Length| Self::Number(tidy(length.in_mm()));
        let mut fields = vec![
            ("nominal_overlap_mm", mm(ov.nominal_overlap)),
            ("play_mm", mm(ov.play)),
            ("nozzle_radius_mm", mm(ov.nozzle_radius)),
            ("nozzle_from_printer", Self::Bool(ov.nozzle_from_printer)),
            ("wear_mm", mm(ov.wear)),
            ("effective_overlap_mm", mm(ov.effective_overlap)),
            ("min_effective_mm", mm(ov.min_effective)),
            ("thin_threshold_mm", mm(ov.thin_threshold)),
            ("shortfall_mm", mm(ov.shortfall)),
            ("overlap_status", ov.status.as_str().into()),
            (
                "warnings",
                Self::List(r.warnings.iter().map(|w| w.as_str().into()).collect()),
            ),
        ];
        if let Some(ref c) = r.contact {
            fields.push(("contact", contact_value(c)));
        }
        Self::Object(fields)
    }
}

fn contact_value(c: &ContactReport) -> ReportValue<'_> {
    let pt = |p: Point2| {
        ReportValue::List(vec![
            ReportValue::Number(tidy(p.x.in_mm())),
            ReportValue::Number(tidy(p.y.in_mm())),
        ])
    };
    let mut fields = vec![
        ("root_mm", pt(c.root)),
        ("contact_mm", pt(c.contact)),
        ("lever_mm", pt(c.lever)),
        (
            "lever_length_mm",
            ReportValue::Number(tidy(c.lever_length.in_mm())),
        ),
        (
            "contact_normal",
            ReportValue::List(vec![
                ReportValue::Number(tidy(c.contact_normal.x)),
                ReportValue::Number(tidy(c.contact_normal.y)),
            ]),
        ),
        ("opening_sense", c.opening_sense.as_str().into()),
        (
            "frictionless_lever_arm_mm",
            ReportValue::Number(tidy(c.frictionless_lever_arm.in_mm())),
        ),
        (
            "radial_projection_mm",
            ReportValue::Number(tidy(c.radial_projection.in_mm())),
        ),
        (
            "line_of_action_angle_deg",
            ReportValue::Number(tidy(c.line_of_action_angle.in_degrees())),
        ),
        ("friction", ReportValue::Number(tidy(c.friction))),
        (
            "friction_angle_deg",
            ReportValue::Number(tidy(c.friction_angle.in_degrees())),
        ),
        ("action", c.action.as_str().into()),
    ];
    match c.action {
        ContactAction::SelfWedging {
            closing_lever_arm,
            is_neutral,
        } => {
            fields.push((
                "closing_lever_arm_mm",
                ReportValue::Number(tidy(closing_lever_arm.in_mm())),
            ));
            fields.push(("is_neutral", ReportValue::Bool(is_neutral)));
        }
        ContactAction::FrictionDependent {
            frictionless_opening_arm,
            required_friction,
            friction_margin,
        } => {
            fields.push((
                "frictionless_opening_arm_mm",
                ReportValue::Number(tidy(frictionless_opening_arm.in_mm())),
            ));
            fields.push((
                "required_friction",
                ReportValue::Number(tidy(required_friction)),
            ));
            fields.push((
                "friction_margin",
                ReportValue::Number(tidy(friction_margin)),
            ));
        }
        ContactAction::OpensUnderLoad {
            frictionless_opening_arm,
            net_opening_arm,
            required_friction,
            required_undercut,
            required_root_shift,
        } => {
            fields.push((
                "frictionless_opening_arm_mm",
                ReportValue::Number(tidy(frictionless_opening_arm.in_mm())),
            ));
            fields.push((
                "net_opening_arm_mm",
                ReportValue::Number(tidy(net_opening_arm.in_mm())),
            ));
            fields.push((
                "required_friction",
                required_friction.map_or(ReportValue::Null, |v| ReportValue::Number(tidy(v))),
            ));
            fields.push((
                "required_undercut_deg",
                ReportValue::Number(tidy(required_undercut.in_degrees())),
            ));
            fields.push((
                "required_root_shift_mm",
                ReportValue::Number(tidy(required_root_shift.in_mm())),
            ));
        }
    }
    ReportValue::Object(fields)
}

fn parse_positive(subject: &str, value: Length) -> Result<Positive<Length>> {
    let pos = Positive::new(value).map_err(|e| Fault::from(e).about(subject))?;
    if pos.get().in_mm() > REACH {
        return Err(Fault::new(
            FaultCode::OutOfRange,
            subject,
            "length exceeds modeling reach",
        )
        .measured(value, Length::mm(REACH)));
    }
    Ok(pos)
}

fn parse_non_negative(subject: &str, value: Length) -> Result<Length> {
    let mm = value.in_mm();
    if !mm.is_finite() || !(0.0..=REACH).contains(&mm) {
        let limit = if mm > REACH { REACH } else { 0.0 };
        return Err(Fault::new(
            FaultCode::OutOfRange,
            subject,
            "expected a finite length >= 0 within modeling reach",
        )
        .measured(value, Length::mm(limit)));
    }
    Ok(Length::mm(mm + 0.0))
}

fn parse_point2(subject: &str, point: Point2) -> Result<Point2> {
    let (x, y) = (point.x.in_mm(), point.y.in_mm());
    if !x.is_finite() || !y.is_finite() || x.abs() > REACH || y.abs() > REACH {
        return Err(Fault::new(
            FaultCode::OutOfReach,
            subject,
            "coordinates must be finite and within modeling reach",
        ));
    }
    Ok(Point2::new(Length::mm(x + 0.0), Length::mm(y + 0.0)))
}
