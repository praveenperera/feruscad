//! Design-level cantilever flex-arm strain screening for `.fcad` and Rust `Design`.

use feruscad_kernel::REACH;
use feruscad_units::{Length, Quantity};

use super::beam::{RootTransition, peak_strain};
use super::evidence::{FailingTravel, MIN_FILLET_RATIO, RootStress, StrainBasis, model_limit};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::name::Name;
use crate::part::Part;
use crate::report::{Answer, AnswerKey, Basis, Detail, Limits, ReportValue, Subject, Verdict};
use crate::require::Requirement;
use crate::text::{plain, tidy};

/// Analytic bending-strain screening requirement for a cantilever flex arm on a part.
///
/// Screens a uniform rectangular cantilever of free length `L`, thickness `t`,
/// nominal engagement travel `y`, optional worst-case over-travel / stop deflection
/// `max_travel`, and optional root fillet radius `r` (applying stepped-bar bending
/// `K_t`). Fails whenever nominal or over-travel strain exceeds `allowed_strain`
/// or the beam violates slender small-deflection bounds (`L < 3t` or `y/L > 0.20`).
/// Warns when the root is unfilleted (`Sharp`), below `r/t = 0.05`, or when manual
/// over-travel is unstopped.
#[derive(Clone, Debug, PartialEq)]
pub struct CantileverFlex {
    part: Name,
    label: Option<Name>,
    length: Length,
    thickness: Length,
    deflection: Length,
    max_travel: Option<Length>,
    root: RootTransition,
    allowed_strain: f64,
}

/// Structured screening measurements included in report JSON and CLI `--json`.
#[derive(Clone, Debug, PartialEq)]
pub struct FlexScreenReport {
    /// Free length `L` from clamp to load point.
    pub length: Length,
    /// Constant bending thickness `t`.
    pub thickness: Length,
    /// Nominal engagement tip deflection `y`.
    pub deflection: Length,
    /// Declared worst-case manual over-travel / stop deflection, if any.
    pub max_travel: Option<Length>,
    /// Declared inner root fillet radius `r`, if any.
    pub root_fillet: Option<Length>,
    /// Root stress-concentration status (`SharpCorner`, `SmallFillet`, or `Filleted`).
    pub root_stress: RootStress,
    /// Allowable fractional strain limit.
    pub allowed_strain: f64,
    /// Nominal root bending strain at `deflection`.
    pub nominal_strain: f64,
    /// Concentrated root bending strain at `deflection` (`nominal_strain * K_t`), if filleted.
    pub nominal_concentrated_strain: Option<f64>,
    /// Nominal root bending strain at `max_travel`, if declared.
    pub max_travel_strain: Option<f64>,
    /// Concentrated root bending strain at `max_travel`, if filleted and declared.
    pub max_travel_concentrated_strain: Option<f64>,
    /// Governing strain compared against `allowed_strain`.
    pub governing_strain: f64,
    /// Which travel envelope exceeded `allowed_strain`, if any.
    pub failing_travel: Option<FailingTravel>,
    /// Scope of the strain evaluation.
    pub basis: StrainBasis,
    /// Whether manual over-travel was left unstopped / unchecked.
    pub overtravel_unchecked: bool,
    /// Analytic screening never replaces physical coupon testing.
    pub requires_physical_test: bool,
}

fn check_length(subject: &str, what: &str, value: Length) -> Result<Length> {
    let mm = value.in_mm();
    if mm.is_finite() && mm > 0.0 && mm <= REACH {
        Ok(Length::mm(mm + 0.0))
    } else {
        let fault = Fault::new(
            FaultCode::OutOfRange,
            format!("{subject}, {what}"),
            "expected a positive length within reach",
        );
        Err(fault.measured(value, Length::mm(REACH)))
    }
}

impl CantileverFlex {
    /// Create a cantilever flex-arm screening requirement for `part`.
    ///
    /// Defaults to an unfilleted sharp root (`RootTransition::Sharp`) and no
    /// over-travel stop (`max_travel: None`), both of which raise warnings until
    /// specified with [`with_root_fillet`](Self::with_root_fillet) and
    /// [`with_max_travel`](Self::with_max_travel).
    pub fn new(
        part: &Part,
        length: Length,
        thickness: Length,
        deflection: Length,
        allowed_strain: f64,
    ) -> Result<Self> {
        let subject = format!("part {}", part.name());
        let length = check_length(&subject, "length", length)?;
        let thickness = check_length(&subject, "thickness", thickness)?;
        let deflection = check_length(&subject, "deflection", deflection)?;
        if !(allowed_strain.is_finite() && allowed_strain > 0.0 && allowed_strain < 1.0) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                format!("{subject}, allowed_strain"),
                "allowable strain must be a fraction strictly between 0 and 1 (e.g. 0.015 for 1.5%)",
            )
            .measured(Quantity::number(allowed_strain), Quantity::number(0.02)));
        }
        let nominal = peak_strain(length, thickness, deflection);
        if !(nominal.is_finite() && nominal > 0.0 && nominal < 1.0) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                format!("{subject}, deflection"),
                "nominal bending strain must stay strictly below 1.0",
            )
            .measured(Quantity::number(nominal), Quantity::number(1.0)));
        }
        Ok(Self {
            part: part.name().clone(),
            label: None,
            length,
            thickness,
            deflection,
            max_travel: None,
            root: RootTransition::Sharp,
            allowed_strain: allowed_strain + 0.0,
        })
    }

    /// Declare the worst-case manual over-travel / stop deflection.
    pub fn with_max_travel(mut self, max_travel: Length) -> Result<Self> {
        let subject = format!("part {}", self.part);
        let max_travel = check_length(&subject, "max_travel", max_travel)?;
        if max_travel < self.deflection {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                format!("{subject}, max_travel"),
                "max_travel must be at least the nominal deflection",
            )
            .measured(max_travel, self.deflection));
        }
        let strain = peak_strain(self.length, self.thickness, max_travel);
        if !(strain.is_finite() && strain > 0.0 && strain < 1.0) {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                format!("{subject}, max_travel"),
                "over-travel bending strain must stay strictly below 1.0",
            )
            .measured(Quantity::number(strain), Quantity::number(1.0)));
        }
        self.max_travel = Some(max_travel);
        Ok(self)
    }

    /// Declare a circular root fillet radius `r` at the clamp transition.
    pub fn with_root_fillet(mut self, radius: Length) -> Result<Self> {
        let subject = format!("part {}", self.part);
        let radius = check_length(&subject, "root_fillet", radius)?;
        if radius >= self.length {
            return Err(Fault::new(
                FaultCode::OutOfRange,
                format!("{subject}, root_fillet"),
                "root_fillet radius must be shorter than the free length",
            )
            .measured(radius, self.length));
        }
        self.root = RootTransition::Filleted(radius);
        Ok(self)
    }

    /// Label this arm when a single part carries more than one cantilever flex check.
    pub fn with_label(mut self, label: &str) -> Result<Self> {
        self.label = Some(Name::new(label)?);
        Ok(self)
    }

    /// The owning part name.
    pub fn part(&self) -> &Name {
        &self.part
    }

    /// Optional arm label.
    pub fn label(&self) -> Option<&Name> {
        self.label.as_ref()
    }

    pub(crate) fn key(&self) -> AnswerKey {
        AnswerKey {
            subject: Subject::CantileverFlex,
            parts: vec![self.part.clone()],
            detail: self.label.clone().map(Detail::FlexArm),
        }
    }

    /// Evaluate the analytic screen and produce a structured [`Answer`].
    pub(crate) fn answer(&self) -> Answer {
        let root_stress = RootStress::of(self.root, self.thickness);
        let factor = root_stress.factor();
        let nominal_strain = peak_strain(self.length, self.thickness, self.deflection);
        let nominal_concentrated_strain = factor.map(|k| nominal_strain * k);
        let nominal_effective = nominal_concentrated_strain.unwrap_or(nominal_strain);

        let max_travel_strain = self
            .max_travel
            .map(|travel| peak_strain(self.length, self.thickness, travel));
        let max_travel_concentrated_strain =
            max_travel_strain.zip(factor).map(|(strain, k)| strain * k);
        let max_effective = max_travel_concentrated_strain.or(max_travel_strain);

        let governing_strain = max_effective.unwrap_or(nominal_effective);
        let limit_issue = model_limit(
            self.length,
            self.thickness,
            self.deflection,
            self.max_travel,
        );
        let basis = limit_issue.map_or(StrainBasis::AnalyticScreening, |(b, _)| b);

        let failing_travel = if basis == StrainBasis::BeamTooStubby {
            None
        } else if nominal_effective > self.allowed_strain {
            Some(FailingTravel::Nominal)
        } else if max_effective.is_some_and(|s| s > self.allowed_strain) {
            Some(FailingTravel::MaxTravel)
        } else {
            None
        };

        let root_fillet = match self.root {
            RootTransition::Sharp => None,
            RootTransition::Filleted(r) => Some(r),
        };
        let screen = FlexScreenReport {
            length: self.length,
            thickness: self.thickness,
            deflection: self.deflection,
            max_travel: self.max_travel,
            root_fillet,
            root_stress,
            allowed_strain: self.allowed_strain,
            nominal_strain,
            nominal_concentrated_strain,
            max_travel_strain,
            max_travel_concentrated_strain,
            governing_strain,
            failing_travel,
            basis,
            overtravel_unchecked: self.max_travel.is_none(),
            requires_physical_test: true,
        };

        let mut assumptions = vec![
            "uniform rectangular cantilever beam (L >= 3t, y/L <= 0.20) with stepped-bar bending K_t = 1 + 0.18 * (r/t)^(-0.66) for r/t >= 0.05".into(),
            "analytic screening only: printed-layer adhesion, creep, and repeated-cycle fatigue require a physical coupon test".into(),
        ];
        if root_stress.is_sharp() {
            assumptions.push(
                "root fillet omitted: linear-elastic K_t is singular at a sharp 90-degree corner and real notch concentration is uncontrolled".into(),
            );
        }
        if self.max_travel.is_none() {
            assumptions.push(
                "manual over-travel stop omitted: only nominal engagement deflection was screened"
                    .into(),
            );
        }

        let fmt_strain = |x: f64| plain(tidy(x));
        let fmt_factor = |x: f64| plain((x * 100.0).round() / 100.0);
        let fmt_ratio = |x: f64| plain((x * 1000.0).round() / 1000.0);

        let root_desc = match root_stress {
            RootStress::SharpCorner => "sharp 90-degree root (K_t unmodeled)".to_owned(),
            RootStress::SmallFillet { ratio, factor } => format!(
                "small root fillet r/t = {} < {MIN_FILLET_RATIO} (extrapolated K_t = {})",
                fmt_ratio(ratio),
                fmt_factor(factor)
            ),
            RootStress::Filleted { ratio, factor } => {
                format!("K_t = {} at r/t = {}", fmt_factor(factor), fmt_ratio(ratio))
            }
        };

        let (verdict, is_warning, text) = if basis == StrainBasis::BeamTooStubby {
            let min_length = self.thickness * 3.0;
            (
                Verdict::Fails(Basis::Bounded),
                false,
                format!(
                    "free length {} is less than 3 thicknesses ({min_length}); slender cantilever beam screening does not apply",
                    self.length
                ),
            )
        } else if let Some(which) = failing_travel {
            let extra_deflection = if basis == StrainBasis::OutsideSmallDeflectionLimit {
                "; also exceeds 20% small-deflection limit (y/L > 0.20)"
            } else {
                ""
            };
            let detail = match which {
                FailingTravel::Nominal => {
                    if let Some(conc) = nominal_concentrated_strain {
                        format!(
                            "nominal engagement {} concentrated root strain {} exceeds allowable {} (nominal {}, {root_desc}){extra_deflection}",
                            self.deflection,
                            fmt_strain(conc),
                            fmt_strain(self.allowed_strain),
                            fmt_strain(nominal_strain),
                        )
                    } else {
                        format!(
                            "nominal engagement {} strain {} exceeds allowable {} ({root_desc}){extra_deflection}",
                            self.deflection,
                            fmt_strain(nominal_strain),
                            fmt_strain(self.allowed_strain),
                        )
                    }
                }
                FailingTravel::MaxTravel => {
                    let travel = self.max_travel.expect("failing max travel is present");
                    let max_nom = max_travel_strain.expect("max travel strain is present");
                    if let Some(conc) = max_travel_concentrated_strain {
                        format!(
                            "maximum over-travel {} concentrated root strain {} exceeds allowable {} (nominal {} is {} <= {}; over-travel nominal {}, {root_desc}){extra_deflection}",
                            travel,
                            fmt_strain(conc),
                            fmt_strain(self.allowed_strain),
                            self.deflection,
                            fmt_strain(nominal_effective),
                            fmt_strain(self.allowed_strain),
                            fmt_strain(max_nom),
                        )
                    } else {
                        format!(
                            "maximum over-travel {} strain {} exceeds allowable {} (nominal {} is {} <= {}; {root_desc}){extra_deflection}",
                            travel,
                            fmt_strain(max_nom),
                            fmt_strain(self.allowed_strain),
                            self.deflection,
                            fmt_strain(nominal_effective),
                            fmt_strain(self.allowed_strain),
                        )
                    }
                }
            };
            (Verdict::Fails(Basis::Bounded), false, detail)
        } else if basis == StrainBasis::OutsideSmallDeflectionLimit {
            let max_allowed = self.length * 0.20;
            let text = if self.deflection > max_allowed {
                format!(
                    "nominal deflection {} exceeds 20% of free length {} (limit {max_allowed}); small-deflection beam screening does not apply",
                    self.deflection, self.length
                )
            } else {
                let travel = self.max_travel.expect("over-travel exceeds 20%");
                format!(
                    "maximum over-travel {} exceeds 20% of free length {} (limit {max_allowed}); small-deflection beam screening does not apply",
                    travel, self.length
                )
            };
            (Verdict::Fails(Basis::Bounded), false, text)
        } else {
            let mut warnings = Vec::new();
            match root_stress {
                RootStress::SharpCorner => warnings.push(
                    "sharp 90-degree root has unmodeled stress concentration (K_t is singular; add root_fillet with r/t >= 0.05)".to_owned(),
                ),
                RootStress::SmallFillet { ratio, factor } => warnings.push(format!(
                    "root fillet r/t = {} is below {MIN_FILLET_RATIO} (extrapolated K_t = {}; increase root_fillet)",
                    fmt_ratio(ratio),
                    fmt_factor(factor),
                )),
                RootStress::Filleted { .. } => {}
            }
            if self.max_travel.is_none() {
                warnings.push(
                    "manual over-travel is unstopped and unchecked (add max_travel for the travel stop)".to_owned(),
                );
            }
            let summary = match (self.max_travel.zip(max_travel_strain), factor) {
                (Some((travel, max_nom)), Some(k)) => format!(
                    "nominal {} concentrated strain {} (raw {}), max travel {} concentrated strain {} (raw {}); {root_desc}",
                    self.deflection,
                    fmt_strain(nominal_strain * k),
                    fmt_strain(nominal_strain),
                    travel,
                    fmt_strain(max_nom * k),
                    fmt_strain(max_nom),
                ),
                (None, Some(k)) => format!(
                    "nominal {} concentrated strain {} (raw {}); {root_desc}",
                    self.deflection,
                    fmt_strain(nominal_strain * k),
                    fmt_strain(nominal_strain),
                ),
                (Some((travel, max_nom)), None) => format!(
                    "nominal {} strain {}, max travel {} strain {}; {root_desc}",
                    self.deflection,
                    fmt_strain(nominal_strain),
                    travel,
                    fmt_strain(max_nom),
                ),
                (None, None) => format!(
                    "nominal {} strain {}; {root_desc}",
                    self.deflection,
                    fmt_strain(nominal_strain),
                ),
            };
            if warnings.is_empty() {
                (
                    Verdict::Holds(Basis::Bounded),
                    false,
                    format!(
                        "governing root strain ({summary}). Analytic screening only; verify printed layer adhesion and fatigue with a physical test"
                    ),
                )
            } else {
                (
                    Verdict::Holds(Basis::Bounded),
                    true,
                    format!(
                        "warning: {}. {summary}. Analytic screening only; verify with a physical test",
                        warnings.join("; ")
                    ),
                )
            }
        };

        let answer = Answer {
            is_warning,
            measured: Some(Quantity::number(tidy(governing_strain))),
            limits: Some(Limits::AtMost(Quantity::number(tidy(self.allowed_strain)))),
            assumptions,
            ..Answer::new(Subject::CantileverFlex, verdict, text)
        }
        .with_flex_screen(screen);
        self.key().apply(answer)
    }
}

impl From<CantileverFlex> for Requirement {
    fn from(flex: CantileverFlex) -> Self {
        Self::of_cantilever_flex(flex)
    }
}

impl Digested for RootTransition {
    fn digest_into(&self, d: &mut Digester) {
        match self {
            Self::Sharp => d.text("sharp"),
            Self::Filleted(radius) => {
                d.text("filleted");
                radius.digest_into(d);
            }
        }
    }
}

impl Digested for CantileverFlex {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            part,
            label,
            length,
            thickness,
            deflection,
            max_travel,
            root,
            allowed_strain,
        } = self;
        d.all(&[part, length, thickness, deflection, root]);
        d.added("label", label.as_ref());
        d.added("max_travel", max_travel.as_ref());
        d.number(*allowed_strain);
    }
}

impl<'a> From<&'a FlexScreenReport> for ReportValue<'a> {
    fn from(own: &'a FlexScreenReport) -> Self {
        let mm = |length: Length| Self::Number(tidy(length.in_mm()));
        let opt_mm = |length: Option<Length>| length.map_or(Self::Null, mm);
        let opt_num = |value: Option<f64>| value.map_or(Self::Null, |v| Self::Number(tidy(v)));
        Self::Object(vec![
            ("length_mm", mm(own.length)),
            ("thickness_mm", mm(own.thickness)),
            ("deflection_mm", mm(own.deflection)),
            ("max_travel_mm", opt_mm(own.max_travel)),
            ("root_fillet_mm", opt_mm(own.root_fillet)),
            ("root_transition", own.root_stress.as_str().into()),
            ("fillet_ratio", opt_num(own.root_stress.ratio())),
            ("k_t", opt_num(own.root_stress.factor())),
            ("allowed_strain", Self::Number(tidy(own.allowed_strain))),
            ("nominal_strain", Self::Number(tidy(own.nominal_strain))),
            (
                "nominal_concentrated_strain",
                opt_num(own.nominal_concentrated_strain),
            ),
            ("max_travel_strain", opt_num(own.max_travel_strain)),
            (
                "max_travel_concentrated_strain",
                opt_num(own.max_travel_concentrated_strain),
            ),
            ("governing_strain", Self::Number(tidy(own.governing_strain))),
            (
                "failing_travel",
                Self::text_or_null(own.failing_travel.map(FailingTravel::as_str)),
            ),
            ("basis", own.basis.as_str().into()),
            ("overtravel_unchecked", Self::Bool(own.overtravel_unchecked)),
            (
                "requires_physical_test",
                Self::Bool(own.requires_physical_test),
            ),
        ])
    }
}
