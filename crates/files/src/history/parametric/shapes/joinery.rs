//! Joint generators with their sizes, and the solids that come out of them.
use super::solid_op::JointChange;
use super::terms::*;
use super::*;
use serde::{Deserialize, Serialize};

/// How a hinge pin is retained.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Retention {
    /// Flexible prongs, with their allowable strain.
    Snaps(f64),
    /// A cut length of filament.
    Filament,
    /// Interference in millimeters.
    Pressed(f64),
    /// Screw hole diameter in millimeters.
    Screw(f64),
}

impl From<k::HingePin> for Retention {
    fn from(pin: k::HingePin) -> Self {
        match pin {
            k::HingePin::Snaps { allowed_strain } => Self::Snaps(allowed_strain),
            k::HingePin::Filament => Self::Filament,
            k::HingePin::Pressed { by } => Self::Pressed(by),
            k::HingePin::Screw { hole } => Self::Screw(hole),
        }
    }
}
impl From<Retention> for k::HingePin {
    fn from(pin: Retention) -> Self {
        match pin {
            Retention::Snaps(allowed_strain) => Self::Snaps { allowed_strain },
            Retention::Filament => Self::Filament,
            Retention::Pressed(by) => Self::Pressed { by },
            Retention::Screw(hole) => Self::Screw { hole },
        }
    }
}

/// Construction of a barrel hinge.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Barrel {
    /// Both leaves print together.
    InPlace,
    /// Separate pin, glued when no retainer is specified.
    Pin(Option<Retention>),
}

mirror! {
    /// The way that a thread winds.
    Hand { Left, Right }
    /// The outline of a nut.
    NutShape { Hex, Square }
    /// How a nut goes into its pocket.
    NutWay { Across, Along }
}

enum Product {
    Pair(Box<k::Joint>),
    Tongue(Box<k::SnapTongue>),
    Pocket(Box<k::Pocket>),
    Latch(Box<k::SnapLatch>),
}

fn hinge(spec: k::HingeSpec, style: Barrel) -> Result<k::Joint, k::JointError> {
    match style {
        Barrel::InPlace => k::print_in_place_hinge(spec),
        Barrel::Pin(held) => k::pin_hinge(spec, held.map(Into::into)),
    }
}
fn bearing(spec: k::BearingSpec, split: bool) -> Result<k::Pocket, k::JointError> {
    if split {
        k::split_bearing_seat(spec)
    } else {
        k::bearing_seat(spec)
    }
}

macro_rules! specifications {
    ($($variant:ident $ctor:ident $kind:ident => $make:path, $product:ident
        [$( $size:ident : $unit:ident ),*] { $( $option:ident : $ty:ty ),* } ( $( $extra:ident : $et:ty ),* );)+) => {
        /// Joint dimensions in SDK units or as formulas, with the generator's discrete options.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all="snake_case", deny_unknown_fields)]
        pub enum Spec<F> {
            $(
                #[doc=stringify!($kind)]
                $variant {
                    $(#[doc=stringify!($unit)] $size:F,)*
                    $(#[doc=stringify!($option)] $option:$ty,)*
                    $(#[doc=stringify!($extra)] $extra:$et,)*
                },
            )+
        }
        impl Spec<f64> {
            $(
                #[doc=concat!("Record the inputs of ",stringify!($kind),".")]
                pub fn $ctor(spec:k::$kind,$($extra:$et),*)->Self {
                    Self::$variant { $($size:spec.$size,)* $($option:spec.$option.into(),)* $($extra,)* }
                }
            )+
            fn build(self)->Result<Product,k::JointError> {
                match self {
                    $(Self::$variant {$($size,)* $($option,)* $($extra,)*}=>{
                        let spec=k::$kind {$($size,)* $($option:$option.into(),)*};
                        $make(spec,$($extra),*).map(|made|Product::$product(Box::new(made)))
                    })+
                }
            }
        }
        impl<F> Spec<F> {
            /// Map each dimension, preserving the generator, units and options.
            pub fn try_map<T,E>(&self,mut f:impl FnMut(&'static str,Dimension,&F)->Result<T,E>)->Result<Spec<T>,E>{
                Ok(match self {
                    $(Self::$variant {$($size,)* $($option,)* $($extra,)*}=>Spec::$variant {
                        $($size:f(stringify!($size),Dimension::$unit,$size)?,)*
                        $($option:*$option,)* $($extra:*$extra,)*
                    },)+
                })
            }
            pub(super) fn dimensions_mut(&mut self)->Vec<&mut F> {
                match self {
                    $(Self::$variant {$($size,)* ..}=>vec![$($size),*],)+
                }
            }
        }
    }
}

specifications! {
    Hinge hinge HingeSpec => hinge, Pair
        [length:LENGTH,pin:LENGTH,leaf:LENGTH,thickness:LENGTH,wall:LENGTH,clearance:LENGTH] {knuckles:usize} (style:Barrel);
    BoxHinge box_hinge BoxHingeSpec => k::box_hinge, Pair
        [length:LENGTH,height:LENGTH,lid:LENGTH,pin:LENGTH,wall:LENGTH,clearance:LENGTH] {knuckles:usize,held:Retention} ();
    FlatHinge flat_hinge FlatHingeSpec => k::flat_hinge, Pair
        [pin:LENGTH,neck:LENGTH,width:LENGTH,reach:LENGTH,thickness:LENGTH,from:ANGLE,to:ANGLE,at:ANGLE,grip:LENGTH,wall:LENGTH,clearance:LENGTH] {} ();
    Dovetail dovetail DovetailSpec => k::dovetail, Pair
        [length:LENGTH,neck:LENGTH,height:LENGTH,wall:LENGTH,clearance:LENGTH] {} ();
    BoltLatch bolt_latch BoltLatchSpec => k::bolt_latch, Pair
        [travel:LENGTH,width:LENGTH,height:LENGTH,apart:LENGTH,wall:LENGTH,clearance:LENGTH] {} ();
    Bayonet bayonet BayonetSpec => k::bayonet, Pair
        [diameter:LENGTH,grip:LENGTH,height:LENGTH,turn:ANGLE,wall:LENGTH,clearance:LENGTH] {lugs:usize} ();
    ScrewLid screw_lid ScrewLidSpec => k::screw_lid, Pair
        [diameter:LENGTH,height:LENGTH,pitch:LENGTH,wall:LENGTH,clearance:LENGTH] {hand:Hand} ();
    SnapFit snap_fit SnapFitSpec => k::snap_fit, Pair
        [length:LENGTH,thickness:LENGTH,width:LENGTH,grip:LENGTH,clearance:LENGTH,lead:ANGLE,wall:LENGTH] {allowed_strain:f64} ();
    SnapRing snap_ring SnapRingSpec => k::snap_ring, Pair
        [diameter:LENGTH,grip:LENGTH,height:LENGTH,clearance:LENGTH,wall:LENGTH] {allowed_strain:f64} ();
    BallJoint ball_joint BallJointSpec => k::ball_joint, Pair
        [ball:LENGTH,stem:LENGTH,grip:LENGTH,reach:LENGTH,wall:LENGTH,clearance:LENGTH] {allowed_strain:f64,fingers:usize} ();
    Tongue snap_tongue SnapTongueSpec => k::snap_tongue, Tongue
        [length:LENGTH,thickness:LENGTH,width:LENGTH,wall:LENGTH,grip:LENGTH,clearance:LENGTH,gap:LENGTH,land:LENGTH,lead:ANGLE] {allowed_strain:f64} ();
    Latch snap_latch SnapLatchSpec => k::snap_latch, Latch
        [length:LENGTH,thickness:LENGTH,height:LENGTH,lid:LENGTH,grip:LENGTH,clearance:LENGTH,gap:LENGTH,nose:LENGTH,lead:ANGLE,tab:LENGTH] {allowed_strain:f64,modulus:f64,least_force:f64,most_force:f64} ();
    Insert insert_pocket InsertSpec => k::insert_pocket, Pocket
        [diameter:LENGTH,length:LENGTH,hole:LENGTH,thread:LENGTH,spare:LENGTH,wall:LENGTH] {} ();
    Nut nut_pocket NutSpec => k::nut_pocket, Pocket
        [across:LENGTH,thickness:LENGTH,screw:LENGTH,grip:LENGTH,tip:LENGTH,wall:LENGTH,clearance:LENGTH] {shape:NutShape,way:NutWay} ();
    Bearing bearing BearingSpec => bearing, Pocket
        [bore:LENGTH,outer:LENGTH,width:LENGTH,wall:LENGTH,clearance:LENGTH] {hole:Option<f64>,closed:bool} (split:bool);
}

/// The selected solid of a joint generator.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    /// Stationary half.
    First,
    /// Moving half.
    Second,
    /// Stationary half at maximum deflection.
    BentFirst,
    /// Moving half at maximum deflection.
    BentSecond,
    /// Separate hinge pin.
    Extra,
    /// Snap tongue.
    Tongue,
    /// Cutout for a snap tongue.
    Window,
    /// Pocket cutter.
    Cutter,
    /// Resting latch arm.
    Arm,
    /// Deflected latch arm.
    Pulled,
}

impl Output {
    pub(super) fn half(self) -> Option<k::JointHalf> {
        match self {
            Self::First | Self::BentFirst => Some(k::JointHalf::First),
            Self::Second | Self::BentSecond => Some(k::JointHalf::Second),
            _ => None,
        }
    }
}

/// Side of a lap cut.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Piece with the tongue.
    Back,
    /// Piece with the recess.
    Front,
}

/// The sizes of a joint as a leaf of a recipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent, bound = "T: WrittenTerms")]
pub struct JointSpec<T: Terms>(pub Box<Spec<T::Size>>);

impl<A: Terms, B: Terms> Term<A, B> for JointSpec<A> {
    type Out = JointSpec<B>;
    fn translate<L: Translate<A, B>>(
        self,
        _: &'static str,
        by: &mut L,
    ) -> Result<JointSpec<B>, L::Error> {
        let spec = self.0.try_map(|label, unit, size| {
            let measure = if unit == Dimension::ANGLE {
                Measure::Angle
            } else {
                Measure::Length
            };
            by.size(measure, label, size.clone())
        });
        Ok(JointSpec(Box::new(spec?)))
    }
}

impl Walk for JointSpec<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        out.extend(self.0.dimensions_mut());
    }
}

impl<F> Spec<F> {
    pub(super) fn is_latch(&self) -> bool {
        matches!(self, Self::Latch { .. })
    }
}

impl Output {
    /// Whether the generator makes such a solid.
    pub(super) fn fits<F>(self, spec: &Spec<F>) -> bool {
        match self {
            Self::Arm | Self::Pulled => spec.is_latch(),
            Self::Tongue | Self::Window => matches!(spec, Spec::Tongue { .. }),
            Self::Cutter => matches!(
                spec,
                Spec::Nut { .. } | Spec::Bearing { .. } | Spec::Insert { .. }
            ),
            Self::Extra => matches!(
                spec,
                Spec::BoxHinge { .. }
                    | Spec::BoltLatch { .. }
                    | Spec::Bearing { split: true, .. }
                    | Spec::Hinge {
                        style: Barrel::Pin(_),
                        ..
                    }
            ),
            Self::BentFirst | Self::BentSecond => matches!(
                spec,
                Spec::SnapFit { .. }
                    | Spec::SnapRing { .. }
                    | Spec::BallJoint { .. }
                    | Spec::Tongue { .. }
                    | Spec::Latch { .. }
                    | Spec::Insert { .. }
            ),
            Self::First | Self::Second => true,
        }
    }
}

impl Build<'_> {
    fn product(&self, spec: JointSpec<Evaluated>) -> Result<Product, RebuildError> {
        spec.0.build().map_err(|e| self.failure(e))
    }

    pub(super) fn joint(
        &self,
        spec: JointSpec<Evaluated>,
        output: Output,
        changes: Vec<JointChange<Evaluated>>,
    ) -> Result<Solid, RebuildError> {
        let mut joint = match self.product(spec)? {
            Product::Pair(joint) => *joint,
            Product::Tongue(t) => match output {
                Output::Tongue => return Ok(t.tongue),
                Output::Window => return Ok(t.window),
                _ => t.joint,
            },
            Product::Latch(l) => match output {
                Output::Arm => return Ok(l.arm),
                Output::Pulled => return Ok(l.pulled),
                _ => l.joint,
            },
            Product::Pocket(p) => match output {
                Output::Cutter => return Ok(p.cutter),
                _ => p.joint,
            },
        };
        let absent = || self.failure("joint does not provide the selected output");
        if output == Output::Extra {
            return joint.extra().map(|e| (*e.solid).clone()).ok_or_else(absent);
        }
        let half = output.half().ok_or_else(absent)?;
        for change in changes {
            joint = match change {
                JointChange::Join { tool } => {
                    joint.join(half, &tool.0).map_err(self.step.shape())?
                }
                JointChange::Cut { tool } => joint.cut(half, &tool.0).map_err(self.step.shape())?,
                JointChange::Latch { spec, place } => {
                    let Product::Latch(latch) = self.product(spec)? else {
                        return Err(absent());
                    };
                    joint
                        .with_latch(&latch, place.0)
                        .map_err(|e| self.failure(e))?
                }
            };
        }
        let solid = match output {
            Output::BentFirst => &joint.forced().ok_or_else(absent)?.first,
            Output::BentSecond => &joint.forced().ok_or_else(absent)?.second,
            _ => joint.half(half),
        };
        Ok((**solid).clone())
    }

    /// The pin that holds two pieces of a stock together at a seam.
    pub(super) fn pin(
        &self,
        stock: &Solid,
        on: Plane,
        center: k::V2,
        diameter: f64,
        depth: f64,
    ) -> Result<Solid, RebuildError> {
        let frame = Affine::onto(on);
        let is_inside = |z| stock.contains(frame.point(v3(center.x, center.y, z)));
        if ![-depth, 0., depth].into_iter().all(is_inside) {
            return Err(self.failure("pin no longer spans the stock at this seam"));
        }
        loose_pin(center, diameter, depth)
            .and_then(|pin| pin.moved(frame))
            .map_err(self.step.shape())
    }
}

/// A loose split pin with a chamfer at both ends, in the seam's local frame.
pub fn loose_pin(at: k::V2, diameter: f64, depth: f64) -> Result<Solid, k::ShapeError> {
    let r = diameter / 2.;
    let edge = (r * 0.2).min(0.5);
    let sections = [
        (r - edge, -depth),
        (r, edge - depth),
        (r, depth - edge),
        (r - edge, depth),
    ]
    .into_iter()
    .map(|(radius, z)| {
        let circle = k::Loop::circle(radius)?.moved(k::Affine2::shift(at.x, at.y))?;
        Ok(k::Section::at_height(k::Profile::new(circle)?, z))
    })
    .collect::<Result<Vec<_>, k::ShapeError>>()?;
    k::loft(&sections, Tolerance::default())
}
