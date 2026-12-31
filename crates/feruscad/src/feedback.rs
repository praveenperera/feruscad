//! Fit coupons, physical print records and predictions tested on unseen runs

mod calibrate;
mod coupon;
mod desired;
mod fit_calibrate;
mod fit_coupon;
mod marks;
mod record;

pub use calibrate::{
    Accuracy, CALIPER_RESOLUTION_MM, CalibrationStatus, MeasuredRange, MeasuredSummary, Prediction,
    RunCounts, SizeBias, SizeVariation, Unpredictable, UnpredictedReading, Validation, calibrate,
    validate_calibration,
};
pub use coupon::{Coupon, CouponManifest, CouponSpec, Target};
pub use desired::{DesiredFit, GapReview, GapVerdict, review_gap};
pub use fit_calibrate::{
    FitAnswer, GapEvidence, SIZE_TOLERANCE_MM, SeenTrial, SizeBasis, SizeEvidence, SupportedFit,
    SupportedGap, observed_fit, query_fit,
};
pub use record::{
    CheckKind, FailureMode, FailureModes, FitGeometry, FitResult, FitTrial, KnownSetup, Label,
    Lean, MeasuredCheck, ObservedFit, Orientation, Outcome, PrintDate, PrintLog, PrintRun,
    PriorPrediction, Reading, Setup, Size,
};
