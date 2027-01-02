//! Printer compensation is lowered to ordinary equations before solving the graph.
use crate::history::parametric::{
    Formula, FormulaError, ModelError, Parameters, ParametricModel, formula_error,
};

/// A printer calibration in millimetres. Gaps are per side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannedPrinter {
    /// Nozzle diameter.
    pub nozzle: f64,
    /// Printed layer thickness.
    pub layer_height: f64,
    /// Added to an upright hole diameter.
    pub hole_compensation: f64,
    /// Permanent joints may have interference.
    pub press: f64,
    /// Hand assembled friction fit.
    pub snug: f64,
    /// Free travel with little play.
    pub sliding: f64,
    /// Free rotation with room to spare.
    pub loose: f64,
    /// Longest piece that fits on the bed in any quarter turn, if the bed is known.
    pub bed_room: Option<f64>,
}

/// Printer fit classes, ordered from tight to loose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitClass {
    /// Permanent joints.
    Press,
    /// Hand assembled friction.
    Snug,
    /// Free travel with little play.
    Sliding,
    /// Free rotation.
    Loose,
}

/// Authored definition retained alongside the ordinary formula used by exporters.
#[derive(Clone, Debug, PartialEq)]
pub enum PrinterDerived {
    /// Compensated upright hole diameter.
    Hole {
        /// Diameter after printing.
        nominal: Formula,
    },
    /// One side of a mating pair.
    Gap {
        /// Required clearance class.
        fit: FitClass,
    },
    /// Height of the first layer.
    FirstLayer,
    /// Diameter of the nozzle.
    Nozzle,
    /// Longest piece that fits on the bed.
    BedRoom,
}

impl PlannedPrinter {
    pub(super) fn check(self) -> Result<(), FormulaError> {
        let Self {
            nozzle,
            layer_height,
            hole_compensation,
            press,
            snug,
            sliding,
            loose,
            bed_room,
        } = self;
        if !(0.1..=2.).contains(&nozzle)
            || !(0.05..=1.).contains(&layer_height)
            || !(-1.0..=2.).contains(&hole_compensation)
            || !(-0.5..=2.).contains(&press)
            || !(0. ..=2.).contains(&snug)
            || !(press <= snug && snug <= sliding && sliding <= loose && loose <= 2.)
            || bed_room.is_some_and(|room| !(1.0..=10_000.).contains(&room))
        {
            return Err(FormulaError::Printer(
                "invalid calibration or unordered gaps",
            ));
        }
        Ok(())
    }

    /// The same with the longest piece that its bed takes.
    pub fn with_bed_room(self, room: f64) -> Result<Self, FormulaError> {
        let profile = Self {
            bed_room: Some(room),
            ..self
        };
        profile.check()?;
        Ok(profile)
    }

    /// Whether it has all values that a rule needs.
    pub fn supports(self, rule: &PrinterDerived) -> Result<(), FormulaError> {
        if matches!(rule, PrinterDerived::BedRoom) && self.bed_room.is_none() {
            return Err(FormulaError::Printer("the count of pieces needs the bed"));
        }
        Ok(())
    }
}

impl PrinterDerived {
    /// Equation for a particular calibration.
    pub fn equation(&self, printer: PlannedPrinter) -> Formula {
        match self {
            Self::Hole { nominal } => (nominal.clone().positive_length()
                + Formula::mm(printer.hole_compensation))
            .positive_length(),
            Self::Gap { fit } => Formula::mm(match fit {
                FitClass::Press => printer.press,
                FitClass::Snug => printer.snug,
                FitClass::Sliding => printer.sliding,
                FitClass::Loose => printer.loose,
            }),
            Self::FirstLayer => Formula::mm(printer.layer_height),
            Self::Nozzle => Formula::mm(printer.nozzle),
            Self::BedRoom => Formula::mm(printer.bed_room.unwrap_or(f64::NAN)),
        }
    }
}

impl ParametricModel {
    /// Current printer, if any.
    pub fn printer(&self) -> Option<PlannedPrinter> {
        self.parameters().printer()
    }
    /// Switch calibration, solving all dependent equations and invalidating verdicts.
    pub fn with_printer(&self, printer: PlannedPrinter) -> Result<Self, ModelError> {
        for (name, _) in self.parameters().formulas() {
            if let Some(rule) = self.parameters().printer_rule(name) {
                printer
                    .supports(rule)
                    .map_err(|why| formula_error("printer", why))?;
            }
        }
        let mut own = self.own.clone();
        own.parameters = own
            .parameters
            .recalibrated(printer)
            .map_err(|why| formula_error("printer", why))?;
        self.changed(own, "changed printer calibration")
    }
}

impl Parameters {
    /// Printer dimensions and per-side clearances in press, snug, sliding, loose order.
    pub fn calibration(
        nozzle: f64,
        layer_height: f64,
        hole_compensation: f64,
        [press, snug, sliding, loose]: [f64; 4],
    ) -> Result<PlannedPrinter, FormulaError> {
        let profile = PlannedPrinter {
            nozzle,
            layer_height,
            hole_compensation,
            press,
            snug,
            sliding,
            loose,
            bed_room: None,
        };
        profile.check()?;
        Ok(profile)
    }
    /// Define a compensated diameter.
    pub fn hole(nominal: Formula) -> PrinterDerived {
        PrinterDerived::Hole { nominal }
    }
    /// How many pieces a length needs so that each fits on the bed with room for its joint.
    ///
    /// `room` is a parameter with the [`PrinterDerived::BedRoom`] of the printer, and `reach` how
    /// much longer than its share the joint makes a piece.
    pub fn pieces(length: Formula, room: Formula, reach: Formula) -> Formula {
        let ceiling = |f: Formula| -(-f).floor();
        let one = || Formula::number(1.);
        let left = room.clone() - reach;
        let share = ceiling(length.clone() / left - Formula::number(1e-9));
        let over = ceiling((length - room - Formula::mm(1e-9)) / Formula::mm(1.));
        let is_over = over.maximum(Formula::number(0.)).min(one());
        one() + is_over * (share - one())
    }
    /// Define a gap from a printer fit name.
    pub fn gap(name: &str) -> Result<PrinterDerived, FormulaError> {
        Ok(PrinterDerived::Gap {
            fit: match name {
                "press" => FitClass::Press,
                "snug" => FitClass::Snug,
                "sliding" => FitClass::Sliding,
                "loose" => FitClass::Loose,
                _ => return Err(FormulaError::Printer("unknown fit class")),
            },
        })
    }
}

impl PrinterDerived {
    /// Nominal diameter for a hole.
    pub fn nominal(&self) -> Option<&Formula> {
        if let Self::Hole { nominal } = self {
            Some(nominal)
        } else {
            None
        }
    }
    /// Printer fit for a gap.
    pub fn fit(&self) -> Option<&'static str> {
        if let Self::Gap { fit } = self {
            Some(match fit {
                FitClass::Press => "press",
                FitClass::Snug => "snug",
                FitClass::Sliding => "sliding",
                FitClass::Loose => "loose",
            })
        } else {
            None
        }
    }
}
