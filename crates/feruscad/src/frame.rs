//! Round bars between points, joined into frames and trusses

use std::collections::HashMap;

use feruscad_kernel::{
    self as kernel, BarRadius, FrameBodies, FrameError, FrameErrorKind, Tolerance, V3,
};
use feruscad_units::{Angle, Length};

use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result, coded};
use crate::operation::{Source, Transform};
use crate::parametric::{Dim, DimPoint3, Wave};
use crate::point::Point3;
use crate::solid::Solid;

/// A round bar whose middle line runs from one point to another
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// Where it starts
    pub from: Point3,
    /// Where it ends
    pub to: Point3,
    /// Half its thickness
    pub radius: Length,
}

/// How bars are joined into a frame
#[derive(Clone, Debug, Default)]
pub struct FrameOptions {
    /// The radius of the ball around each point. Without one, each ball is a seventh larger than the
    /// thickest bar that it joins
    pub ball: Option<Length>,
    /// Keep only what lies inside of this solid, such as everything above the bed
    pub trim: Option<Solid>,
    /// Whether it may fall into several bodies, for example posts that a plate joins later
    pub bodies: FrameBodies,
}

impl Digested for Bar {
    fn digest_into(&self, d: &mut Digester) {
        let Self { from, to, radius } = self;
        d.all(&[from, to, radius]);
    }
}

impl Bar {
    /// A bar between two points
    pub fn new(from: impl Into<Point3>, to: impl Into<Point3>, radius: Length) -> Self {
        let (from, to) = (from.into(), to.into());
        Self { from, to, radius }
    }

    /// The bar alone, with flat ends
    pub fn solid(&self) -> Result<Solid> {
        Solid::bar_dim(self.from, self.to, self.radius)
    }

    /// How far it leans from upright, from 0 to 90 degrees
    ///
    /// It prints without supports up to the limit of the printer for overhangs, if its lower end
    /// stands on something. A bar that hangs from its upper end starts in the air
    pub fn lean(&self) -> Result<Angle> {
        kernel::rod_lean(self.from.into(), self.to.into())
            .step("lean of a bar")
            .map(Angle::degrees)
    }
}

impl Solid {
    /// A round bar with editable endpoints and radius.
    pub fn bar_dim(
        from: impl Into<DimPoint3>,
        to: impl Into<DimPoint3>,
        radius: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let (from, to, radius) = (from.into(), to.into(), radius.into());
        let recipe = Wave::Bar(from.clone(), to.clone(), radius.clone());
        recipe.tag().unmixed().step("bar")?;
        let solid = kernel::rod(
            from.value().into(),
            to.value().into(),
            radius.value().in_mm(),
            Tolerance::STANDARD,
        )
        .step("bar")?;
        Ok(Source::Bar.make(solid).wave(recipe, &[]))
    }

    /// Join equal-radius bars between indexed points. Each endpoint keeps its formulas.
    pub fn frame_dim(
        points: &[DimPoint3],
        bars: &[(usize, usize)],
        radius: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let radius = radius.into();
        let recipe = Wave::Frame(points.to_vec(), bars.to_vec(), radius.clone());
        recipe.tag().unmixed().step("frame")?;
        let vertices = points.iter().map(|p| p.value().into()).collect::<Vec<_>>();
        let solid = kernel::frame(
            &vertices,
            bars,
            BarRadius::Even(radius.value().in_mm()),
            &Default::default(),
        )
        .map_err(|e| of_frame(e, &FrameOptions::default()))?;
        Ok(Source::Frame.make(solid).wave(recipe, &[]))
    }

    /// Joins round bars into one solid, with a ball around each point where they end
    ///
    /// Bars that start or end at the same point meet there. They may also cross in the middle
    pub fn frame(bars: &[Bar], how: &FrameOptions) -> Result<Self> {
        let mut points: Vec<V3> = Vec::new();
        let mut known: HashMap<[u64; 3], usize> = HashMap::new();
        let mut number = |p: Point3| {
            let p = V3::from(p);
            // both zeros are the same place
            let key = [p.x, p.y, p.z].map(|x| (x + 0.0).to_bits());
            *known.entry(key).or_insert_with(|| {
                points.push(p);
                points.len() - 1
            })
        };
        let pairs: Vec<(usize, usize)> = bars
            .iter()
            .map(|b| (number(b.from), number(b.to)))
            .collect();
        let radii: Vec<f64> = bars.iter().map(|b| b.radius.in_mm()).collect();
        let options = kernel::FrameOptions {
            ball: how.ball.map(Length::in_mm),
            trim: how.trim.as_ref().map(|s| &*s.0),
            bodies: how.bodies,
            tolerance: Tolerance::STANDARD,
        };
        kernel::frame(&points, &pairs, BarRadius::Each(&radii), &options)
            .map_err(|e| of_frame(e, how))
            .and_then(|s| {
                let mut d = Digester::default();
                bars.digest_into(&mut d);
                how.ball.digest_into(&mut d);
                d.text(match how.bodies {
                    FrameBodies::One => "one",
                    FrameBodies::Several => "several",
                });
                let parameters = d.end();
                match &how.trim {
                    Some(trim) => Transform::TrimFrame
                        .on(trim, [])
                        .with(&parameters)
                        .named(s, "wire frame")
                        .of_trimmed_frame(&points, &pairs, bars, how, trim),
                    None => {
                        let solid = Source::Frame.evaluated(s, "wire frame", Some(parameters));
                        Ok(
                            if how.ball.is_none()
                                && how.bodies == FrameBodies::One
                                && bars.iter().all(|b| b.radius == bars[0].radius)
                            {
                                solid.wave(
                                    Wave::Frame(
                                        points
                                            .into_iter()
                                            .map(|p| Point3::from(p).into())
                                            .collect(),
                                        pairs,
                                        bars[0].radius.into(),
                                    ),
                                    &[],
                                )
                            } else {
                                solid
                            },
                        )
                    }
                }
            })
    }
}

/// The fault for a frame. Bars go by their number in the list, and points by their place, as the
/// caller never numbered them
fn of_frame(e: FrameError, how: &FrameOptions) -> Fault {
    use FrameErrorKind as Kind;
    let fault = |code: FaultCode, reason: String| Fault::new(code, "frame", reason);
    let plain = |code: FaultCode| fault(code, e.kind.to_string());
    let made = match e.kind {
        Kind::Empty => plain(FaultCode::EmptyList),
        // every point here comes from a bar, and every bar has its radius
        Kind::NoPoint { .. } | Kind::UnusedPoint { .. } | Kind::BadCount { .. } => {
            plain(FaultCode::BadOptions)
        }
        Kind::NoLength { .. } => plain(FaultCode::Degenerate),
        Kind::SameBar { .. } => plain(FaultCode::SameBar),
        Kind::SamePlace { .. } => fault(
            FaultCode::ClosePoints,
            "two bars end less than 0.01 mm apart, and not at one point".into(),
        )
        .hint("use the same point for both"),
        Kind::PassesPoint { bar, .. } => fault(
            FaultCode::PassesPoint,
            format!("bar {bar} passes a point where others end"),
        )
        .hint("end the bar at that point, and go on with a second one"),
        Kind::OutOfReach { .. } => fault(
            FaultCode::OutOfReach,
            "an end of a bar is not a number or farther than 1 km away".into(),
        ),
        Kind::BadRadius { .. } | Kind::BadBall => plain(FaultCode::BadSize),
        Kind::SmallBall { least, .. } => {
            let small = fault(
                FaultCode::SmallBall,
                "the balls do not cover the ends of the bars at this point".into(),
            );
            match how.ball {
                Some(ball) => small.at_least(ball, Length::mm(least)),
                None => small,
            }
        }
        Kind::Apart { .. } => fault(
            FaultCode::Apart,
            "this point is not in one body with the start of the first bar".into(),
        )
        .hint("add a bar between them, or allow `FrameBodies::Several`"),
        Kind::CutOff => plain(FaultCode::Apart).hint("trim less, or allow `FrameBodies::Several`"),
        Kind::Nothing => plain(FaultCode::NothingLeft),
        Kind::Shape(kind) => {
            let (code, hint) = coded(kind);
            hint.into_iter().fold(plain(code), Fault::hint)
        }
    };
    match e.place {
        Some(p) => made.at(FaultPlace::Space(p.into())),
        None => made,
    }
}
