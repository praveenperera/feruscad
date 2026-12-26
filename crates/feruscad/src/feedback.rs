//! Fit coupons, physical print records and predictions tested on unseen runs

mod calibrate;
mod coupon;
mod record;

pub use calibrate::{
    Accuracy, CALIPER_RESOLUTION_MM, CalibrationStatus, MeasuredRange, MeasuredSummary, Prediction,
    RunCounts, Unpredictable, UnpredictedReading, Validation, calibrate, validate_calibration,
};
pub use coupon::{Coupon, CouponManifest, CouponSpec, Target};
pub use record::{
    CheckKind, FailureMode, FailureModes, FitResult, KnownSetup, Label, Lean, MeasuredCheck,
    Orientation, Outcome, PrintDate, PrintLog, PrintRun, PriorPrediction, Reading, Setup, Size,
};
