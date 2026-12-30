//! Editable joint generators, their individual outputs and placed body constructions.
use super::*;
use crate::parametric::{Boolean, PlannedDirection};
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

macro_rules! choice {
    ($name:ident, $a:ident, $b:ident) => {
        #[doc=concat!("Joint option corresponding to the kernel ", stringify!($name), ".")]
        #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[doc=stringify!($a)]
            $a,
            #[doc=stringify!($b)]
            $b,
        }
        impl From<k::$name> for $name {
            fn from(value: k::$name) -> Self {
                match value {
                    k::$name::$a => Self::$a,
                    k::$name::$b => Self::$b,
                }
            }
        }
        impl From<$name> for k::$name {
            fn from(value: $name) -> Self {
                match value {
                    $name::$a => Self::$a,
                    $name::$b => Self::$b,
                }
            }
        }
    };
}
choice!(Hand, Left, Right);
choice!(NutShape, Hex, Square);
choice!(NutWay, Across, Along);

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
            fn dimensions_mut(&mut self)->Vec<&mut F> {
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
    fn half(self) -> Option<k::JointHalf> {
        match self {
            Self::First | Self::BentFirst => Some(k::JointHalf::First),
            Self::Second | Self::BentSecond => Some(k::JointHalf::Second),
            _ => None,
        }
    }
}

/// One modification to the selected half, before any deflection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Change<O, F, M> {
    /// Union with an editable body.
    Join(O),
    /// Subtract an editable tool.
    Cut(O),
    /// Attach a snap latch on the stationary half.
    Latch {
        /// The arm and its deflection model.
        spec: Box<Spec<F>>,
        /// From latch coordinates to the joint.
        place: M,
    },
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

/// Persistent wall selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Wall<N, D, F> {
    /// Feature name and cap or side.
    Named(N),
    /// Mean outward direction within an angular tolerance.
    Facing(D, F),
}

/// An editable body or nested input to joinery.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields name the geometric inputs")]
pub enum Joinery {
    Stock(Box<Operand>),
    Part {
        name: Key,
        bodies: Vec<(Key, Self)>,
        place: PlannedTransform,
    },
    Pin {
        stock: Box<Self>,
        on: PlannedPlane,
        at: [Formula; 2],
        diameter: Formula,
        depth: Formula,
    },
    Lap {
        stock: Box<Self>,
        side: Side,
        at: PlannedPlane,
        end: PlannedPlane,
        wall: Wall<FaceName, PlannedDirection, Formula>,
        thickness: Formula,
        clearance: Formula,
        cut: Formula,
        tip: Formula,
    },
    Joint {
        spec: Box<Spec<Formula>>,
        output: Output,
        changes: Vec<Change<Self, Formula, PlannedTransform>>,
    },
    Move {
        stock: Box<Self>,
        by: PlannedTransform,
    },
    Boolean {
        base: Box<Self>,
        op: Boolean,
        tool: Box<Self>,
    },
}

impl Joinery {
    pub(super) fn operands(&self) -> Vec<&Operand> {
        let mut out = Vec::new();
        self.visit(&mut |node| {
            if let Self::Stock(stock) = node {
                out.push(stock.as_ref())
            }
        });
        out
    }

    fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Self)) {
        f(self);
        match self {
            Self::Stock(_) => {}
            Self::Move { stock, .. } | Self::Pin { stock, .. } | Self::Lap { stock, .. } => {
                stock.visit(f)
            }
            Self::Part { bodies, .. } => {
                for (_, body) in bodies {
                    body.visit(f)
                }
            }
            Self::Boolean { base, tool, .. } => {
                base.visit(f);
                tool.visit(f);
            }
            Self::Joint { changes, .. } => {
                for change in changes {
                    if let Change::Join(body) | Change::Cut(body) = change {
                        body.visit(f);
                    }
                }
            }
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        match self {
            Self::Stock(stock) => all.extend(stock.formulas_mut()),
            Self::Part { bodies, place, .. } => {
                all.extend(place.formulas_mut());
                for (_, body) in bodies {
                    all.extend(body.formulas_mut());
                }
            }
            Self::Pin {
                stock,
                on,
                at,
                diameter,
                depth,
            } => {
                all.extend(stock.formulas_mut());
                all.extend(on.formulas_mut());
                all.extend(at);
                all.extend([diameter, depth]);
            }
            Self::Lap {
                stock,
                at,
                end,
                wall,
                thickness,
                clearance,
                cut,
                tip,
                ..
            } => {
                all.extend(stock.formulas_mut());
                all.extend(at.formulas_mut());
                all.extend(end.formulas_mut());
                if let Wall::Facing(d, off) = wall {
                    all.extend(d.formulas_mut());
                    all.push(off);
                }
                all.extend([thickness, clearance, cut, tip]);
            }
            Self::Joint { spec, changes, .. } => {
                all.extend(spec.dimensions_mut());
                for change in changes {
                    match change {
                        Change::Cut(tool) | Change::Join(tool) => all.extend(tool.formulas_mut()),
                        Change::Latch { spec, place } => {
                            all.extend(spec.dimensions_mut());
                            all.extend(place.formulas_mut());
                        }
                    }
                }
            }
            Self::Move { stock, by } => {
                all.extend(stock.formulas_mut());
                all.extend(by.formulas_mut());
            }
            Self::Boolean { base, tool, .. } => {
                all.extend(base.formulas_mut());
                all.extend(tool.formulas_mut());
            }
        }
        all
    }

    pub(super) fn check(&self, model: &ModelParts, name: &Key) -> Result<(), ModelError> {
        let mut nodes = Vec::new();
        self.visit(&mut |node| nodes.push(node));
        let bad = |why| ModelError::InvalidShape {
            feature: name.clone(),
            why,
        };
        let sizes = |s| model.check_sizes(name.as_str(), s);
        let check_spec = |spec: &Spec<Formula>| {
            spec.try_map(|label, unit, f| {
                model
                    .parameters
                    .as_kind(f, unit)
                    .map_err(|e| formula_error(label, e))
            })
        };
        for node in nodes {
            match node {
                Self::Stock(_) | Self::Boolean { .. } => {}
                Self::Part { bodies, place, .. } => {
                    if bodies.is_empty() {
                        return Err(bad("a placed part needs a body"));
                    }
                    let mut seen = std::collections::BTreeSet::new();
                    for (key, _) in bodies {
                        if !seen.insert(key) {
                            return Err(ModelError::Twice { name: key.clone() });
                        }
                    }
                    place.check_rigid(name)?;
                    sizes(place.sizes())?;
                }
                Self::Move { by, .. } => {
                    by.check_rigid(name)?;
                    sizes(by.sizes())?;
                }
                Self::Pin {
                    stock: _,
                    on,
                    at,
                    diameter,
                    depth,
                } => {
                    sizes(on.sizes())?;
                    sizes(lengths("center", at).collect())?;
                    sizes(vec![
                        Sized::positive("diameter", diameter),
                        Sized::positive("depth", depth),
                    ])?;
                }
                Self::Lap {
                    at,
                    end,
                    wall,
                    thickness,
                    clearance,
                    cut,
                    tip,
                    ..
                } => {
                    sizes(at.sizes())?;
                    sizes(end.sizes())?;
                    if let Wall::Facing(d, off) = wall {
                        sizes(d.sizes())?;
                        sizes(vec![Sized::angle("tolerance", off)])?;
                    }
                    sizes(vec![
                        Sized::positive("thickness", thickness),
                        Sized::length("clearance", clearance),
                        Sized::length("cut", cut),
                        Sized::length("tip", tip),
                    ])?;
                }
                Self::Joint {
                    spec,
                    output,
                    changes,
                } => {
                    check_spec(spec)?;
                    let compatible = match output {
                        Output::Arm | Output::Pulled => matches!(**spec, Spec::Latch { .. }),
                        Output::Tongue | Output::Window => matches!(**spec, Spec::Tongue { .. }),
                        Output::Cutter => matches!(
                            **spec,
                            Spec::Nut { .. } | Spec::Bearing { .. } | Spec::Insert { .. }
                        ),
                        Output::Extra => matches!(
                            **spec,
                            Spec::BoxHinge { .. }
                                | Spec::BoltLatch { .. }
                                | Spec::Bearing { split: true, .. }
                                | Spec::Hinge {
                                    style: Barrel::Pin(_),
                                    ..
                                }
                        ),
                        Output::BentFirst | Output::BentSecond => matches!(
                            **spec,
                            Spec::SnapFit { .. }
                                | Spec::SnapRing { .. }
                                | Spec::BallJoint { .. }
                                | Spec::Tongue { .. }
                                | Spec::Latch { .. }
                                | Spec::Insert { .. }
                        ),
                        Output::First | Output::Second => true,
                    };
                    if !compatible || (!changes.is_empty() && output.half().is_none()) {
                        return Err(bad("incompatible joint output"));
                    }
                    for change in changes {
                        if let Change::Latch { spec, place } = change {
                            if output.half() != Some(k::JointHalf::First)
                                || !matches!(**spec, Spec::Latch { .. })
                            {
                                return Err(bad("a snap latch attaches to the first half"));
                            }
                            check_spec(spec)?;
                            place.check_rigid(name)?;
                            sizes(place.sizes())?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Build<'_> {
    fn product(&self, spec: &Spec<Formula>) -> Result<Product, RebuildError> {
        spec.try_map(|_, _, f| self.value(f))?
            .build()
            .map_err(|e| self.failure(e))
    }

    fn joint_body(
        &self,
        spec: &Spec<Formula>,
        output: Output,
        changes: &[Change<Joinery, Formula, PlannedTransform>],
        states: &mut Vec<SketchState>,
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
            Product::Pocket(p) => {
                if output == Output::Cutter {
                    return Ok(p.cutter);
                } else {
                    p.joint
                }
            }
        };
        let absent = || self.failure("joint does not provide the selected output");
        if output == Output::Extra {
            return joint.extra().map(|e| (*e.solid).clone()).ok_or_else(absent);
        }
        let half = output.half().ok_or_else(absent)?;
        for change in changes {
            joint = match change {
                Change::Join(tool) => joint
                    .join(half, &self.joinery(tool, states)?)
                    .map_err(self.step.shape())?,
                Change::Cut(tool) => joint
                    .cut(half, &self.joinery(tool, states)?)
                    .map_err(self.step.shape())?,
                Change::Latch { spec, place } => {
                    let Product::Latch(latch) = self.product(spec)? else {
                        return Err(absent());
                    };
                    let place = place
                        .resolve(self.parameters)
                        .map_err(|e| self.step.frame(e))?;
                    joint
                        .with_latch(&latch, place)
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

    pub(super) fn joinery(
        &self,
        body: &Joinery,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let v = |f| self.value(f);
        let moved = |s: Solid, by: &PlannedTransform| {
            let place = by
                .resolve(self.parameters)
                .map_err(|e| self.step.frame(e))?;
            s.moved(place.map()).map_err(self.step.shape())
        };
        match body {
            Joinery::Stock(stock) => Ok((*self.input(stock, states)?).clone()),
            Joinery::Move { stock, by } => moved(self.joinery(stock, states)?, by),
            Joinery::Boolean { base, op, tool } => {
                let a = self.joinery(base, states)?;
                let b = self.joinery(tool, states)?;
                match op {
                    Boolean::Join => a.union(&b),
                    Boolean::Cut => a.cut(&b),
                    Boolean::Common => a.intersect(&b),
                }
                .map_err(self.step.shape())
            }
            Joinery::Part { bodies, place, .. } => {
                let mut parts = bodies
                    .iter()
                    .map(|(_, body)| self.joinery(body, states))
                    .collect::<Result<Vec<_>, _>>()?;
                while parts.len() > 1 {
                    let mut next = Vec::with_capacity(parts.len().div_ceil(2));
                    let mut iter = parts.into_iter();
                    while let Some(left) = iter.next() {
                        next.push(match iter.next() {
                            Some(right) => left.union(&right).map_err(self.step.shape())?,
                            None => left,
                        });
                    }
                    parts = next;
                }
                moved(
                    parts.pop().ok_or_else(|| self.failure("empty part"))?,
                    place,
                )
            }
            Joinery::Pin {
                stock,
                on,
                at,
                diameter,
                depth,
            } => {
                let center = v2(v(&at[0])?, v(&at[1])?);
                let frame = Affine::onto(self.plane(on)?);
                let stock = self.joinery(stock, states)?;
                let depth = v(depth)?;
                if ![-depth, 0., depth]
                    .into_iter()
                    .all(|z| stock.contains(frame.point(v3(center.x, center.y, z))))
                {
                    return Err(self.failure("pin no longer spans the stock at this seam"));
                }
                loose_pin(center, v(diameter)?, depth)
                    .and_then(|pin| pin.moved(frame))
                    .map_err(self.step.shape())
            }
            Joinery::Lap {
                stock,
                side,
                at,
                end,
                wall,
                thickness,
                clearance,
                cut,
                tip,
            } => {
                let stock = self.joinery(stock, states)?;
                let faces = match wall {
                    Wall::Named(face) => stock.choose_named(face).map_err(self.step.lost())?,
                    Wall::Facing(dir, off) => {
                        let dir = dir
                            .resolve(self.parameters)
                            .map_err(|e| self.step.frame(e))?;
                        let topology = stock.topology().map_err(|e| self.failure(e))?;
                        let found = topology
                            .find_faces(&k::FaceFinder::new().facing(dir, v(off)?))
                            .map_err(|e| self.failure(e))?;
                        topology
                            .pick_faces(found.as_slice().iter().copied())
                            .map_err(|e| self.failure(e))?
                    }
                };
                let pieces = stock
                    .split_lap(&k::LapSpec {
                        at: self.plane(at)?,
                        end: self.plane(end)?,
                        faces: &faces,
                        thickness: v(thickness)?,
                        gaps: k::LapGaps {
                            clearance: v(clearance)?,
                            cut: v(cut)?,
                            tip: v(tip)?,
                        },
                        tolerance: Tolerance::STANDARD,
                    })
                    .map_err(|e| self.failure(e))?;
                Ok(match side {
                    Side::Back => pieces.back,
                    Side::Front => pieces.front,
                })
            }
            Joinery::Joint {
                spec,
                output,
                changes,
            } => self.joint_body(spec, *output, changes, states),
        }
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
