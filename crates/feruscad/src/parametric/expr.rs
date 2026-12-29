//! Sizes that keep the formula they came from

use std::fmt;
use std::ops::{Add, Div, Mul, Neg, RangeInclusive, Sub};
use std::sync::atomic::{AtomicU64, Ordering};

use feruscad_files::parametric::{Check, Formula, FormulaError, Key, KeyError, Limit, Parameters};
use feruscad_units::{
    Angle, Area, Density, Force, Length, Mass, Pressure, Quantity, Time, Torque, Typed, Volume,
};

use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, InStep};
use crate::point::{Point2, Point3};
use crate::{Fit, Printer};

mod sealed {
    pub trait Amount: Sized {
        fn amount(self) -> f64;
        fn of_amount(stored: f64) -> Self;
    }
}
use sealed::Amount;

/// A typed quantity, or a plain number, that a formula can give
pub trait ScalarDim: Copy + PartialEq + PartialOrd + fmt::Debug + fmt::Display + Amount {
    /// The value with its dimension beside it
    fn to_quantity(self) -> Quantity;
}

impl Amount for f64 {
    fn amount(self) -> f64 {
        self
    }

    fn of_amount(stored: f64) -> Self {
        stored
    }
}

impl ScalarDim for f64 {
    fn to_quantity(self) -> Quantity {
        Quantity::number(self)
    }
}

/// One set of named parameters. No two scopes of a process have the same
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScopeId(u64);

impl ScopeId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Which scope owns the parameters behind something
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeTag {
    /// No parameter is in it
    Literal,
    Scoped(ScopeId),
    /// Parameters of two scopes are in it, so no single model can hold it
    Conflict,
}

impl ScopeTag {
    pub fn with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Literal, tag) | (tag, Self::Literal) => tag,
            (Self::Scoped(a), Self::Scoped(b)) if a == b => self,
            _ => Self::Conflict,
        }
    }

    pub fn all(tags: impl IntoIterator<Item = Self>) -> Self {
        tags.into_iter().fold(Self::Literal, Self::with)
    }

    /// Refuses a mix of scopes
    pub fn unmixed(self) -> Result<(), ScopeError> {
        match self {
            Self::Literal | Self::Scoped(_) => Ok(()),
            Self::Conflict => Err(ScopeError::Mixed),
        }
    }

    /// Requires that a model with these parameters can hold it
    pub fn within(self, scope: Option<&Scope>) -> Result<(), ScopeError> {
        match (self, scope) {
            (Self::Literal, _) => Ok(()),
            (Self::Conflict, _) => Err(ScopeError::Mixed),
            (Self::Scoped(_), None) => Err(ScopeError::Unattached),
            (Self::Scoped(own), Some(scope)) if own == scope.id => Ok(()),
            (Self::Scoped(_), Some(_)) => Err(ScopeError::Foreign),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Expression {
    Literal,
    Scoped(ScopeId, Formula),
    Conflict,
}

/// A value of now with the formula that gives it again after an edit
///
/// A `Dim` comes from a literal or a [`Param`], and `+`, `-`, `*`, `/`, [`abs`](Self::abs),
/// [`max`](Self::max) and [`squared`](Dim::squared) combine them. Every one of these has a formula, so
/// anything else, such as a square root, does not compile:
///
/// ```compile_fail,E0277
/// # use feruscad::{Dim, degrees, mm};
/// let sum = Dim::fixed(mm(1.0)) + Dim::fixed(degrees(1.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Dim<Q: ScalarDim> {
    value: Q,
    expression: Expression,
}

impl<Q: ScalarDim> Dim<Q> {
    /// A value that no parameter changes
    pub fn fixed(value: Q) -> Self {
        Self {
            value,
            expression: Expression::Literal,
        }
    }

    /// Its value with the parameters as they were declared
    pub fn value(&self) -> Q {
        self.value
    }

    /// The formula behind it, or none when it mixes parameters of two scopes
    pub fn formula(&self) -> Option<Formula> {
        match &self.expression {
            Expression::Literal => Some(Formula::fixed(self.value.to_quantity())),
            Expression::Scoped(_, formula) => Some(formula.clone()),
            Expression::Conflict => None,
        }
    }

    /// Its magnitude
    #[must_use]
    pub fn abs(self) -> Self {
        let value = Q::of_amount(self.value.amount().abs());
        self.mapped(value, Formula::abs)
    }

    /// The larger of the two
    #[must_use]
    pub fn max(self, other: impl Into<Self>) -> Self {
        let other = other.into();
        let value = Q::of_amount(self.value.amount().max(other.value.amount()));
        self.combined(other, value, Formula::max)
    }

    pub(crate) fn tag(&self) -> ScopeTag {
        match self.expression {
            Expression::Literal => ScopeTag::Literal,
            Expression::Scoped(id, _) => ScopeTag::Scoped(id),
            Expression::Conflict => ScopeTag::Conflict,
        }
    }

    pub(crate) fn is_literal(&self) -> bool {
        self.tag() == ScopeTag::Literal
    }

    fn mapped<R: ScalarDim>(self, value: R, by: impl FnOnce(Formula) -> Formula) -> Dim<R> {
        let expression = match self.expression {
            Expression::Literal => Expression::Literal,
            Expression::Scoped(id, formula) => Expression::Scoped(id, by(formula)),
            Expression::Conflict => Expression::Conflict,
        };
        Dim { value, expression }
    }

    fn combined<P: ScalarDim, R: ScalarDim>(
        self,
        other: Dim<P>,
        value: R,
        by: impl FnOnce(Formula, Formula) -> Formula,
    ) -> Dim<R> {
        let expression = match (
            self.tag().with(other.tag()),
            self.formula(),
            other.formula(),
        ) {
            (ScopeTag::Literal, ..) => Expression::Literal,
            (ScopeTag::Scoped(id), Some(a), Some(b)) => Expression::Scoped(id, by(a, b)),
            _ => Expression::Conflict,
        };
        Dim { value, expression }
    }
}

/// The value, and the formula where a parameter gives it
impl<Q: ScalarDim + Digested> Digested for Dim<Q> {
    fn digest_into(&self, d: &mut Digester) {
        let Self { value, expression } = self;
        value.digest_into(d);
        match expression {
            Expression::Literal => d.text("literal"),
            Expression::Scoped(_, formula) => {
                d.text("formula");
                d.text(&formula.to_string());
            }
            Expression::Conflict => d.text("conflict"),
        }
    }
}

impl Dim<Length> {
    /// The area of a square with this side
    #[must_use]
    pub fn squared(self) -> Dim<Area> {
        let value = self.value * self.value;
        self.mapped(value, Formula::squared)
    }
}

/// A named selection in a parameter scope.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    scope: ScopeId,
    key: Key,
    selected: String,
}

impl Choice {
    /// Name to use with the captured model's `with_choice`.
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// The label selected when the SDK design was built.
    pub fn selected(&self) -> &str {
        &self.selected
    }
}

/// A named size of a [`ParamScope`], to build with and to edit later
///
/// It works in formulas as it is or by reference, as in `&width / 2.0`
#[derive(Clone, Debug, PartialEq)]
pub struct Param<Q: ScalarDim> {
    scope: ScopeId,
    key: Key,
    pub(crate) fit: Option<Fit>,
    value: Q,
}

impl<Q: ScalarDim> Param<Q> {
    /// Its name in formulas and in the model
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Its value of now
    pub fn value(&self) -> Q {
        self.value
    }

    /// The formula that is only this parameter
    pub fn dim(&self) -> Dim<Q> {
        Dim {
            value: self.value,
            expression: Expression::Scoped(self.scope, Formula::of(&self.key)),
        }
    }
}

impl<Q: ScalarDim> From<Q> for Dim<Q> {
    fn from(value: Q) -> Self {
        Dim::fixed(value)
    }
}

impl<Q: ScalarDim> From<&Dim<Q>> for Dim<Q> {
    fn from(dim: &Dim<Q>) -> Self {
        dim.clone()
    }
}

impl<Q: ScalarDim> From<Param<Q>> for Dim<Q> {
    fn from(param: Param<Q>) -> Self {
        param.dim()
    }
}

impl<Q: ScalarDim> From<&Param<Q>> for Dim<Q> {
    fn from(param: &Param<Q>) -> Self {
        param.dim()
    }
}

fn scaled<Q: ScalarDim>(size: Dim<Q>, by: Dim<f64>) -> Dim<Q> {
    let value = Q::of_amount(size.value.amount() * by.value);
    size.combined(by, value, |a, b| a * b)
}

fn divided<Q: ScalarDim>(size: Dim<Q>, by: Dim<f64>) -> Dim<Q> {
    let value = Q::of_amount(size.value.amount() / by.value);
    size.combined(by, value, |a, b| a / b)
}

fn ratio<Q: ScalarDim>(size: Dim<Q>, by: Dim<Q>) -> Dim<f64> {
    let value = size.value.amount() / by.value.amount();
    size.combined(by, value, |a, b| a / b)
}

fn area(one: Dim<Length>, other: Dim<Length>) -> Dim<Area> {
    let value = one.value * other.value;
    one.combined(other, value, |a, b| a * b)
}

/// One operator between two families of operands that become a [`Dim`]
macro_rules! between {
    ($trait:ident $method:ident $bounds:tt ($($left:ty),+) $rights:tt -> $made:ty, $by:expr) => {
        $(between!(@left $trait $method $bounds $left, $rights -> $made, $by);)+
    };
    (@left $trait:ident $method:ident $bounds:tt $left:ty, ($($right:ty),+) -> $made:ty, $by:expr) => {
        $(between!(@one $trait $method $bounds $left, $right, $made, $by);)+
    };
    (@one $trait:ident $method:ident [$($bound:tt)*] $left:ty, $right:ty, $made:ty, $by:expr) => {
        impl<$($bound)*> $trait<$right> for $left {
            type Output = $made;
            fn $method(self, other: $right) -> $made {
                $by(self.into(), other.into())
            }
        }
    };
}

macro_rules! operators {
    ($($left:ty),+) => {$(
        impl<Q: ScalarDim, R: Into<Dim<Q>>> Add<R> for $left {
            type Output = Dim<Q>;
            fn add(self, other: R) -> Dim<Q> {
                let (own, other): (Dim<Q>, Dim<Q>) = (self.into(), other.into());
                let value = Q::of_amount(own.value.amount() + other.value.amount());
                own.combined(other, value, |a, b| a + b)
            }
        }

        impl<Q: ScalarDim, R: Into<Dim<Q>>> Sub<R> for $left {
            type Output = Dim<Q>;
            fn sub(self, other: R) -> Dim<Q> {
                let (own, other): (Dim<Q>, Dim<Q>) = (self.into(), other.into());
                let value = Q::of_amount(own.value.amount() - other.value.amount());
                own.combined(other, value, |a, b| a - b)
            }
        }

        impl<Q: ScalarDim> Neg for $left {
            type Output = Dim<Q>;
            fn neg(self) -> Dim<Q> {
                let own: Dim<Q> = self.into();
                let value = Q::of_amount(-own.value.amount());
                own.mapped(value, Neg::neg)
            }
        }

        impl<Q: ScalarDim> Mul<$left> for f64 {
            type Output = Dim<Q>;
            fn mul(self, size: $left) -> Dim<Q> {
                let size: Dim<Q> = size.into();
                let value = Q::of_amount(self * size.value.amount());
                Dim::fixed(self).combined(size, value, |a, b| a * b)
            }
        }
    )+};
}

operators!(Dim<Q>, &Dim<Q>, Param<Q>, &Param<Q>);

between!(Mul mul [Q: ScalarDim] (Dim<Q>, &Dim<Q>, Param<Q>, &Param<Q>)
    (f64, Dim<f64>, &Dim<f64>, Param<f64>, &Param<f64>) -> Dim<Q>, scaled);
between!(Div div [Q: ScalarDim] (Dim<Q>, &Dim<Q>, Param<Q>, &Param<Q>)
    (f64, Dim<f64>, &Dim<f64>, Param<f64>, &Param<f64>) -> Dim<Q>, divided);
between!(Mul mul [] (Dim<Length>, &Dim<Length>, Param<Length>, &Param<Length>)
    (Length, Dim<Length>, &Dim<Length>, Param<Length>, &Param<Length>) -> Dim<Area>, area);

macro_rules! typed {
    ($($kind:ident),+) => {$(
        impl Amount for $kind {
            fn amount(self) -> f64 {
                self.stored()
            }

            fn of_amount(stored: f64) -> Self {
                Self::from_stored(stored)
            }
        }

        impl ScalarDim for $kind {
            fn to_quantity(self) -> Quantity {
                self.into()
            }
        }

        between!(Div div [] (Dim<$kind>, &Dim<$kind>, Param<$kind>, &Param<$kind>)
            ($kind, Dim<$kind>, &Dim<$kind>, Param<$kind>, &Param<$kind>) -> Dim<f64>, ratio);
    )+};
}

typed!(
    Length, Area, Volume, Angle, Mass, Time, Force, Pressure, Density, Torque
);

macro_rules! places {
    ($(#[$doc:meta])* $name:ident, $point:ident, ($($axis:ident: $size:ident),+)) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $(
                #[doc = concat!("Along ", stringify!($axis))]
                pub $axis: Dim<Length>,
            )+
        }

        impl $name {
            /// From its lengths along each axis
            pub fn new($($axis: impl Into<Dim<Length>>),+) -> Self {
                Self { $($axis: $axis.into()),+ }
            }

            /// Where it is now
            pub fn value(&self) -> $point {
                $point { $($axis: self.$axis.value()),+ }
            }

            pub(crate) fn tag(&self) -> ScopeTag {
                ScopeTag::all([$(self.$axis.tag()),+])
            }
        }

        impl From<$point> for $name {
            fn from(p: $point) -> Self {
                Self { $($axis: p.$axis.into()),+ }
            }
        }

        impl From<&$name> for $name {
            fn from(p: &$name) -> Self {
                p.clone()
            }
        }

        impl<$($size: Into<Dim<Length>>),+> From<($($size),+)> for $name {
            fn from(($($axis),+): ($($size),+)) -> Self {
                Self::new($($axis),+)
            }
        }

        impl Add for $name {
            type Output = Self;
            fn add(self, other: Self) -> Self {
                Self { $($axis: self.$axis + other.$axis),+ }
            }
        }
    };
}

places! {
    /// A place in a drawing whose coordinates can be formulas. Two sizes make one
    DimPoint2, Point2, (x: X, y: Y)
}
places! {
    /// A place in space whose coordinates can be formulas. Three sizes make one
    DimPoint3, Point3, (x: X, y: Y, z: Z)
}

/// Why a scope refuses a parameter, or something else refuses what is built from one
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ScopeError {
    /// The name has the wrong form
    #[error(transparent)]
    BadKey(#[from] KeyError),
    /// Two parameters or two guards have one name
    #[error("the scope has {0} already")]
    Taken(Key),
    /// The range has nothing in it, or an end that is no number
    #[error("{name}: the range from {low} to {high} has no finite values")]
    BadRange {
        /// The parameter
        name: Key,
        /// The lower end
        low: Quantity,
        /// The upper end
        high: Quantity,
    },
    /// The value to start with is outside of the range
    #[error("{name}: {value} is outside of its range from {low} to {high}")]
    OutOfRange {
        /// The parameter
        name: Key,
        /// What it was to be
        value: Quantity,
        /// The lower end
        low: Quantity,
        /// The upper end
        high: Quantity,
    },
    /// Parameters of two scopes went into one thing
    #[error("it mixes parameters of two scopes")]
    Mixed,
    /// The parameters are those of another scope
    #[error("its parameters belong to another scope")]
    Foreign,
    /// There are parameters, and nobody gave their scope
    #[error("it has parameters, and no scope is attached")]
    Unattached,
    /// The formula has no value
    #[error(transparent)]
    Formula(#[from] FormulaError),
}

impl From<ScopeError> for Fault {
    fn from(e: ScopeError) -> Self {
        let code = match &e {
            ScopeError::BadKey(_) => FaultCode::BadName,
            ScopeError::Taken(_) => FaultCode::NameTaken,
            ScopeError::BadRange { .. }
            | ScopeError::OutOfRange { .. }
            | ScopeError::Formula(_) => FaultCode::OutOfRange,
            ScopeError::Mixed | ScopeError::Foreign | ScopeError::Unattached => {
                FaultCode::BadOptions
            }
        };
        let fault = Self::new(code, "parameters", e.to_string());
        match e {
            ScopeError::Mixed | ScopeError::Foreign => {
                fault.hint("declare all parameters of a design in one ParamScope")
            }
            ScopeError::Unattached => fault.hint("attach it with Design::with_parameters"),
            _ => fault,
        }
    }
}

impl<T> InStep<T> for Result<T, ScopeError> {
    fn step(self, name: &str) -> crate::fault::Result<T> {
        self.map_err(|e| Fault::from(e).about(name))
    }
}

/// The range in which a declared parameter may be edited
#[derive(Clone, Debug, PartialEq)]
struct Bounds {
    key: Key,
    low: Quantity,
    high: Quantity,
}

#[derive(Clone, Debug, PartialEq)]
struct Guard {
    name: Key,
    left: Formula,
    limit: Limit,
    right: Formula,
}

/// What a scope knows, as a design keeps it
#[derive(Clone, Debug)]
pub(crate) struct Scope {
    id: ScopeId,
    pub(super) parameters: Parameters,
    bounds: Vec<Bounds>,
    guards: Vec<Guard>,
}

/// A condition between formulas that belongs to a scope
pub(crate) struct ScopeCheck {
    /// The name that it needs, or the parameter and the end of its range that it is about
    pub name: CheckName,
    pub reason: String,
    pub check: Check,
}

pub(crate) enum CheckName {
    Chosen(Key),
    Bound(Key, &'static str),
}

/// The named parameters of one design, with their ranges, equations and guards
///
/// Build solids from its [`Param`]s, attach it with
/// [`Design::with_parameters`](crate::Design::with_parameters), and
/// [`Design::to_parametric`](crate::Design::to_parametric) gives a model where they can be edited
///
/// ```
/// use feruscad::{Limit, ParamScope, mm};
///
/// # fn main() -> feruscad::Result<()> {
/// let mut scope = ParamScope::new();
/// let width = scope.declare("width", mm(60.0), mm(20.0)..=mm(250.0))?;
/// let wall = scope.declare("wall", mm(2.0), mm(0.8)..=mm(5.0))?;
/// let room = scope.derive("room", &width - 2.0 * &wall)?;
/// scope.guard("room_for_a_hand", &room, Limit::AtLeast, mm(10.0))?;
/// assert_eq!(room.value(), mm(56.0));
/// # Ok(())
/// # }
/// ```
#[derive(Debug)]
pub struct ParamScope(Scope);

pub(super) enum PrinterRule {
    Gap(Fit),
    Hole(Formula),
}

impl Default for ParamScope {
    fn default() -> Self {
        Self::new()
    }
}

impl ParamScope {
    /// A scope without any parameters, unlike every other one
    pub fn new() -> Self {
        Self(Scope {
            id: ScopeId::next(),
            parameters: Parameters::default(),
            bounds: Vec::new(),
            guards: Vec::new(),
        })
    }

    /// Adds a size that somebody can edit within a range
    ///
    /// The model checks both ends of the range again after every edit
    pub fn declare<Q: ScalarDim>(
        &mut self,
        name: &str,
        value: Q,
        range: RangeInclusive<Q>,
    ) -> Result<Param<Q>, ScopeError> {
        let key: Key = name.parse()?;
        let [low, high] = [range.start(), range.end()].map(|end| end.to_quantity());
        let (least, most) = (low.value, high.value);
        if !(least.is_finite() && most.is_finite() && least <= most) {
            return Err(ScopeError::BadRange {
                name: key,
                low,
                high,
            });
        }
        let quantity = value.to_quantity();
        if !(least..=most).contains(&quantity.value) {
            return Err(ScopeError::OutOfRange {
                name: key,
                value: quantity,
                low,
                high,
            });
        }
        let param = self.add(key, Formula::fixed(quantity))?;
        self.0.bounds.push(Bounds {
            key: param.key.clone(),
            low,
            high,
        });
        Ok(param)
    }

    /// Declare an editable selection from an ordered set of distinct labels.
    pub fn declare_choice(
        &mut self,
        name: &str,
        variants: impl IntoIterator<Item = impl Into<String>>,
        selected: &str,
    ) -> Result<Choice, ScopeError> {
        let key: Key = name.parse()?;
        self.0.parameters = self.parameters().clone().with_choice(
            key.clone(),
            variants.into_iter().map(Into::into).collect(),
            selected,
        )?;
        Ok(Choice {
            scope: self.0.id,
            key,
            selected: selected.into(),
        })
    }

    /// Select a typed size from one formula per label, retaining inactive formulas for edits.
    pub fn lookup<Q: ScalarDim, D: Into<Dim<Q>>>(
        &mut self,
        name: &str,
        choice: &Choice,
        arms: impl IntoIterator<Item = (impl Into<String>, D)>,
    ) -> Result<Param<Q>, ScopeError> {
        ScopeTag::Scoped(choice.scope).within(Some(&self.0))?;
        let key: Key = name.parse()?;
        let arms = arms
            .into_iter()
            .map(|(label, size)| Ok((label.into(), self.formula(&size.into())?)))
            .collect::<Result<_, ScopeError>>()?;
        let parameters =
            self.parameters()
                .clone()
                .with_lookup(key.clone(), choice.key.clone(), arms)?;
        self.install(key, parameters)
    }

    /// The printer's per-side gap for a choice of press, snug, sliding or loose.
    pub fn fit_gap_of(
        &mut self,
        name: &str,
        printer: &Printer,
        choice: &Choice,
    ) -> Result<Param<Length>, ScopeError> {
        ScopeTag::Scoped(choice.scope).within(Some(&self.0))?;
        let key: Key = name.parse()?;
        let parameters = solve(
            self.parameters(),
            self.0.formulas().to_vec(),
            Some(printer),
            None,
        )?
        .with_fit_gap(key.clone(), choice.key.clone())?;
        self.install(key, parameters)
    }

    /// Declare a dimensionless integer driver. Edits also enforce the integer range.
    pub fn declare_count(
        &mut self,
        name: &str,
        value: i32,
        range: RangeInclusive<i32>,
    ) -> Result<Param<f64>, ScopeError> {
        let count = self.declare(
            name,
            f64::from(value),
            f64::from(*range.start())..=f64::from(*range.end()),
        )?;
        self.0.parameters = self.0.parameters.clone().with_integer(count.key(), range)?;
        Ok(count)
    }

    /// Adds a size that follows from the others
    pub fn derive<Q: ScalarDim>(
        &mut self,
        name: &str,
        expr: impl Into<Dim<Q>>,
    ) -> Result<Param<Q>, ScopeError> {
        let key = name.parse()?;
        let formula = self.formula(&expr.into())?;
        self.add(key, formula)
    }

    /// Adds a condition that has to hold after every edit
    ///
    /// A rebuild of the model judges it, also for the values of now
    pub fn guard<Q: ScalarDim>(
        &mut self,
        name: &str,
        left: impl Into<Dim<Q>>,
        limit: Limit,
        right: impl Into<Dim<Q>>,
    ) -> Result<(), ScopeError> {
        let name: Key = name.parse()?;
        if self.0.guards.iter().any(|own| own.name == name) {
            return Err(ScopeError::Taken(name));
        }
        let [left, right] = [left.into(), right.into()].map(|side| self.formula(&side));
        let (left, right) = (left?, right?);
        for side in [&left, &right] {
            self.0.parameters.value_of(side)?;
        }
        self.0.guards.push(Guard {
            name,
            left,
            limit,
            right,
        });
        Ok(())
    }

    /// All parameters with their formulas and values
    pub fn parameters(&self) -> &Parameters {
        &self.0.parameters
    }

    pub(crate) fn scope(&self) -> &Scope {
        &self.0
    }

    fn formula<Q: ScalarDim>(&self, dim: &Dim<Q>) -> Result<Formula, ScopeError> {
        dim.tag().within(Some(&self.0))?;
        dim.formula().ok_or(ScopeError::Mixed)
    }

    /// Register the compensated diameter of an upright hole.
    pub fn printer_hole(
        &mut self,
        name: &str,
        printer: &Printer,
        nominal: impl Into<Dim<Length>>,
    ) -> Result<Param<Length>, ScopeError> {
        let nominal = self.formula(&nominal.into())?;
        self.add_rule(name, printer, PrinterRule::Hole(nominal))
    }

    /// Register one side of a printer fit.
    pub fn printer_gap(
        &mut self,
        name: &str,
        printer: &Printer,
        fit: Fit,
    ) -> Result<Param<Length>, ScopeError> {
        self.add_rule(name, printer, PrinterRule::Gap(fit))
    }

    fn add_rule(
        &mut self,
        name: &str,
        printer: &Printer,
        rule: PrinterRule,
    ) -> Result<Param<Length>, ScopeError> {
        let key: Key = name.parse()?;
        let current = self.parameters();
        if current.formulas().iter().any(|(k, _)| k == &key) {
            return Err(ScopeError::Taken(key));
        }
        let parameters = solve(
            current,
            current.formulas().to_vec(),
            Some(printer),
            Some((key.clone(), rule)),
        )?;
        self.install(key, parameters)
    }

    fn add<Q: ScalarDim>(&mut self, key: Key, formula: Formula) -> Result<Param<Q>, ScopeError> {
        let mut formulas = self.0.parameters.formulas().to_vec();
        if formulas.iter().any(|(own, _)| *own == key) {
            return Err(ScopeError::Taken(key));
        }
        formulas.push((key.clone(), formula));
        let parameters = solve(self.parameters(), formulas, None, None)?;
        self.install(key, parameters)
    }
    fn install<Q: ScalarDim>(
        &mut self,
        key: Key,
        parameters: Parameters,
    ) -> Result<Param<Q>, ScopeError> {
        let parameters = self
            .0
            .integers()
            .try_fold(parameters, |p, (key, range)| p.with_integer(&key, range))?;
        self.0.parameters = parameters;
        Ok(Param {
            scope: self.0.id,
            fit: fit_class(self.parameters(), &key),
            value: Q::of_amount(self.0.parameters.value(&key)?.value),
            key,
        })
    }
}

impl Scope {
    pub fn integers(&self) -> impl Iterator<Item = (Key, RangeInclusive<i32>)> {
        self.formulas().iter().filter_map(|(key, _)| {
            self.parameters
                .integer_bounds(key)
                .map(|range| (key.clone(), range.clone()))
        })
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
    }

    pub fn formulas(&self) -> &[(Key, Formula)] {
        self.parameters.formulas()
    }

    /// The sizes that somebody chose, unlike those that follow from them
    pub fn declared(&self) -> impl Iterator<Item = (&Key, crate::InputValue)> {
        self.bounds
            .iter()
            .map(|own| {
                let value = self.parameters.value(&own.key);
                (
                    &own.key,
                    crate::InputValue::Quantity(value.expect("a declared parameter has a value")),
                )
            })
            .chain(
                self.parameters
                    .choices()
                    .map(|(key, _, selected)| (key, crate::InputValue::Choice(selected.into()))),
            )
    }

    /// The ends of the range of every declared parameter
    pub fn ranges(&self) -> impl Iterator<Item = (&Key, f64, f64)> {
        let bounds = self.bounds.iter();
        bounds.map(|own| (&own.key, own.low.value, own.high.value))
    }

    /// The ranges and the guards, in the order in which they were given
    pub fn checks(&self) -> impl Iterator<Item = ScopeCheck> {
        let bounds = self.bounds.iter().flat_map(|Bounds { key, low, high }| {
            [
                ("_min", Limit::GreaterOrEqual, low),
                ("_max", Limit::LessOrEqual, high),
            ]
            .map(|(end, limit, right)| ScopeCheck {
                name: CheckName::Bound(key.clone(), end),
                reason: format!("{key} {} {right}", limit.as_str()),
                check: Check::Formula {
                    left: Formula::of(key),
                    limit,
                    right: Formula::fixed(*right),
                },
            })
        });
        let guards = self.guards.iter().map(|own| ScopeCheck {
            name: CheckName::Chosen(own.name.clone()),
            reason: format!("{} {} {}", own.left, own.limit.as_str(), own.right),
            check: Check::Formula {
                left: own.left.clone(),
                limit: own.limit,
                right: own.right.clone(),
            },
        });
        bounds.chain(guards)
    }
}

impl Digested for Scope {
    fn digest_into(&self, d: &mut Digester) {
        for (key, labels, selected) in self.parameters.choices() {
            d.text("choice");
            d.text(key.as_str());
            d.text(selected);
            d.count(labels.len());
            for label in labels {
                d.text(label);
            }
        }
        let formulas = self.formulas();
        d.count(formulas.len());
        for (key, formula) in formulas {
            d.text(key.as_str());
            d.text(&formula.to_string());
            if let Some((choice, arms)) = self.parameters.choice_rule(key) {
                d.text("binding");
                d.text(choice.as_str());
                if let Some(arms) = arms {
                    d.count(arms.len());
                    for (label, arm) in arms {
                        d.text(label);
                        d.text(&arm.to_string());
                    }
                } else {
                    d.text("fit gap");
                }
            }
            if let Some(rule) = self.parameters.printer_rule(key) {
                d.text("printer");
                d.text(rule.fit().unwrap_or("hole"));
            }
        }
        let checks: Vec<_> = self.checks().collect();
        d.count(checks.len());
        for own in checks {
            if let CheckName::Chosen(name) = &own.name {
                d.text(name.as_str());
            }
            d.text(&own.reason);
        }
    }
}

pub(super) fn fit_class(p: &Parameters, key: &Key) -> Option<Fit> {
    let label = match p.choice_rule(key) {
        Some((choice, None)) => p.selected(choice)?,
        _ => p.printer_rule(key)?.fit()?,
    };
    Fit::ALL
        .into_iter()
        .find(|fit| label.eq_ignore_ascii_case(fit.as_str()))
}

// Parameters::for_printer appends its own equations. Carry the original rules
// across additions to the scope and the automatic dimensions of a capture.
pub(super) fn solve(
    current: &Parameters,
    mut formulas: Vec<(Key, Formula)>,
    printer: Option<&Printer>,
    extra: Option<(Key, PrinterRule)>,
) -> Result<Parameters, FormulaError> {
    if printer.is_none() && extra.is_none() {
        return current
            .clone()
            .with_equations(formulas.split_off(current.formulas().len()));
    }
    let profile = if let Some(printer) = printer {
        let profile = Parameters::calibration(
            printer.nozzle().in_mm(),
            printer.first_layer().in_mm(),
            printer.hole(Length::ZERO).in_mm(),
            Fit::ALL.map(|f| printer.gap(f).in_mm()),
        )?;
        if current.printer().is_some_and(|p| p != profile) {
            return Err(FormulaError::Printer(
                "the scope and design use different calibrations",
            ));
        }
        profile
    } else if let Some(profile) = current.printer() {
        profile
    } else {
        return Parameters::new(formulas);
    };
    let mut rules = Vec::new();
    formulas.retain(|(key, _)| {
        if let Some(rule) = current.printer_rule(key) {
            rules.push((key.clone(), rule.clone()));
            false
        } else {
            true
        }
    });
    if let Some((key, rule)) = extra {
        rules.push((
            key,
            match rule {
                PrinterRule::Gap(fit) => Parameters::gap(fit.as_str())?,
                PrinterRule::Hole(nominal) => Parameters::hole(nominal),
            },
        ));
    }
    let mut next = Parameters::for_printer(formulas, profile, rules)?;
    for (name, labels, selected) in current.choices() {
        next = next.with_choice(name.clone(), labels.to_vec(), selected)?;
    }
    // Restore all bindings together. Later equations can reference earlier lookups.
    let bindings = current
        .formulas()
        .iter()
        .filter_map(|(key, _)| {
            let (choice, arms) = current.choice_rule(key)?;
            Some((key.clone(), choice.clone(), arms.map(<[_]>::to_vec)))
        })
        .collect();
    next.restore_choice_rules(bindings)
}
