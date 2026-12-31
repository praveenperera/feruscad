use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    ContentInput, FontInput, Formula, FormulaError, Key, Parameters, PlannedLoop, PlannedPoint,
    PlannedRule, PlannedSketch, Reference,
};
use feruscad_kernel::{Direction, Plane, V2, V3};
use feruscad_units::Length;
use sha2::{Digest as _, Sha256};

use super::expr::{Dim, DimPoint2, DimPoint3, ScalarDim, Scope, ScopeTag};
use super::linear::{Equations, Ranges, least};
use super::{DrawingRecipe, LoopRecipe, Outline, ParametricError, SketchRecipe};
use crate::{DimSketchRule, Font, Pin, Point2};

type Result<T> = std::result::Result<T, ParametricError>;

/// The formula of a size, once the scope of its recipe is known to be the one of the model
pub(super) fn exact<Q: ScalarDim>(size: &Dim<Q>) -> Formula {
    size.formula()
        .expect("a recipe is lowered only when its parameters are of one scope")
}

fn signed(size: &Dim<Length>, sign: f64) -> Dim<Length> {
    if size.is_literal() {
        // the sum turns a negative zero into a plain one
        Dim::fixed(size.value() * sign + Length::ZERO)
    } else if sign < 0. {
        -size
    } else {
        size.clone()
    }
}

impl DimPoint3 {
    /// How far it lies along a principal axis
    pub(super) fn along(&self, axis: Direction) -> Dim<Length> {
        let V3 { x, y, z } = axis.vector();
        if x != 0. {
            signed(&self.x, x)
        } else if y != 0. {
            signed(&self.y, y)
        } else {
            signed(&self.z, z)
        }
    }
}

impl DimPoint2 {
    /// The way from the origin of a plane to this place on it
    pub(crate) fn on(&self, plane: Plane) -> DimPoint3 {
        let [x, y] = [plane.x(), plane.y()].map(Direction::vector);
        let along = |axis: fn(V3) -> f64| &self.x * axis(x) + &self.y * axis(y);
        DimPoint3::new(along(|v| v.x), along(|v| v.y), along(|v| v.z))
    }

    fn away_from(&self, base: &Self) -> Self {
        if self == base {
            return Point2::ORIGIN.into();
        }
        Self::new(&self.x - &base.x, &self.y - &base.y)
    }

    fn along(&self, axis: V2) -> Dim<Length> {
        if axis.x != 0. {
            signed(&self.x, axis.x)
        } else {
            signed(&self.y, axis.y)
        }
    }
}

/// How much of the digest of a font is in its name
const FONT_DIGITS: usize = 8;

/// The parameters of a model: those of its scope, and one for each literal size of the builder
#[derive(Clone, Default)]
pub(super) struct Dimensions {
    calibration: Parameters,
    pub(super) printer: Option<crate::Printer>,
    keys: BTreeMap<(*const (), String), Key>,
    formulas: Vec<(Key, Formula)>,
    integers: Vec<(Key, std::ops::RangeInclusive<i32>)>,
    ranges: Ranges,
    /// Each font once, whatever number of texts it has
    fonts: Vec<(Key, FontInput)>,
}

impl Dimensions {
    pub fn of(scope: Option<&Scope>) -> Self {
        Self {
            calibration: scope.map(|s| s.parameters.clone()).unwrap_or_default(),
            integers: scope.into_iter().flat_map(Scope::integers).collect(),
            formulas: scope.map_or_else(Vec::new, |own| own.formulas().to_vec()),
            ranges: scope
                .into_iter()
                .flat_map(Scope::ranges)
                .map(|(key, low, high)| (key.to_string(), (low, high)))
                .collect(),
            ..Self::default()
        }
    }

    pub fn size<T, Q: ScalarDim>(&mut self, owner: &T, label: &str, size: &Dim<Q>) -> Formula {
        let formula = exact(size);
        if !size.is_literal() {
            return formula;
        }
        let id = (std::ptr::from_ref(owner).cast(), label.to_owned());
        if let Some(key) = self.keys.get(&id) {
            return Formula::of(key);
        }
        let key = (self.keys.len() + 1..)
            .map(|n| format!("d{n}_{label}").parse().expect("dimension key"))
            .find(|key| self.is_free(key))
            .expect("a free number");
        self.formulas.push((key.clone(), formula));
        let named = Formula::of(&key);
        self.keys.insert(id, key);
        named
    }

    fn is_free(&self, key: &Key) -> bool {
        self.calibration.selected(key).is_none()
            && self.formulas.iter().all(|(own, _)| own != key)
            && self.fonts.iter().all(|(own, _)| own != key)
    }

    /// The input with a font, whose name follows from what is in the file
    pub fn font(&mut self, font: &Font) -> Result<Reference> {
        let bytes = font.bytes();
        if let Some((key, _)) = self.fonts.iter().find(|(_, own)| own.bytes() == bytes) {
            return Ok(Reference::new(key));
        }
        let digest = format!("{:x}", Sha256::digest(bytes));
        let key: Key = (FONT_DIGITS..=digest.len())
            .map(|digits| format!("font_{}", &digest[..digits]))
            .map(|name| name.parse().expect("font key"))
            .find(|key| self.is_free(key))
            .ok_or_else(|| ParametricError::unsupported("no name is left for a font"))?;
        let input = FontInput::new(bytes).map_err(|why| FormulaError::Content {
            name: key.clone(),
            why: Box::new(why),
        })?;
        let font = Reference::new(&key);
        self.fonts.push((key, input));
        Ok(font)
    }

    /// The sides of a rectangle, which has no outline when one of them is not above zero
    ///
    /// Two sides below zero would turn its corners into those of a rectangle again. The first one
    /// stops at zero then, unless the ranges of the parameters in a side keep that above it
    pub fn sides<T>(
        &mut self,
        owner: &T,
        labels: [&str; 2],
        sides: [&Dim<Length>; 2],
    ) -> [Formula; 2] {
        let width = self.size(owner, labels[0], sides[0]);
        let height = self.size(owner, labels[1], sides[1]);
        if sides.iter().any(|own| own.is_literal()) {
            return [width, height];
        }
        let is_safe = |side: &Formula| self.minimum(side).is_some_and(|least| least > 0.);
        if is_safe(&width) || is_safe(&height) {
            [width, height]
        } else {
            [width.max(Formula::mm(0.)), height]
        }
    }

    /// Reuse an authored fixed calibration, never a choice that happens to match today.
    pub fn printer_gap(&mut self, fit: crate::Fit) -> Result<Key> {
        if let Some((key, _)) = self.formulas.iter().find(|(key, _)| {
            self.calibration
                .printer_rule(key)
                .and_then(|rule| rule.fit())
                == Some(fit.as_str())
        }) {
            return Ok(key.clone());
        }
        self.printer_rule(
            &format!("gap_{}", fit.as_str()),
            super::expr::PrinterRule::Gap(fit),
        )
    }

    pub fn printer_rule(&mut self, prefix: &str, rule: super::expr::PrinterRule) -> Result<Key> {
        let key = (1..)
            .map(|n| format!("{prefix}_{n}").parse().expect("fit key"))
            .find(|key| self.is_free(key))
            .expect("a free number");
        self.calibration = super::expr::solve(
            &self.calibration,
            self.formulas.clone(),
            self.printer.as_ref(),
            Some((key.clone(), rule)),
        )?;
        self.formulas = self.calibration.formulas().to_vec();
        Ok(key)
    }

    pub fn calibrated(&self, gap: &Formula) -> Option<Key> {
        let key = gap.parameters().into_iter().next()?;
        (gap == &Formula::of(&key) && super::expr::fit_class(&self.calibration, &key).is_some())
            .then_some(key)
    }

    pub fn minimum(&self, formula: &Formula) -> Option<f64> {
        least(formula, &self.ranges)
    }

    pub fn parameters(&self) -> Result<Parameters> {
        let solved = super::expr::solve(
            &self.calibration,
            self.formulas.clone(),
            self.printer.as_ref(),
            None,
        )?;
        let fonts = self.fonts.iter();
        let whole = fonts
            .map(|(key, font)| (key.clone(), ContentInput::Font(font.clone())))
            .try_fold(solved, |all, (key, font)| all.with_content(key, font))?;
        let mut integers = self.integers.iter();
        Ok(integers.try_fold(whole, |all, (key, bounds)| {
            all.with_integer(key, bounds.clone())
        })?)
    }

    /// Whether every pair has the same length for every edit of the parameters of the scope
    pub fn always_agree<'a>(
        &self,
        pairs: impl IntoIterator<Item = (&'a Formula, &'a Formula)>,
    ) -> Result<bool> {
        let parameters = self.parameters()?;
        let is_literal = |key: &Key| self.keys.values().any(|own| own == key);
        let mut equations = Equations::new(&parameters, &is_literal);
        Ok(pairs
            .into_iter()
            .all(|(one, other)| equations.always_agree(one, other)))
    }
}

#[derive(Default)]
pub(super) struct Profile {
    points: Vec<PlannedPoint>,
    rules: Vec<PlannedRule>,
    groups: Vec<(Arc<SketchRecipe>, DimPoint2, Vec<Key>)>,
}

pub(super) struct Center {
    pub near: V2,
    pub x: Formula,
    pub y: Formula,
}

impl From<&DimPoint2> for Center {
    fn from(at: &DimPoint2) -> Self {
        Self {
            near: at.value().into(),
            x: exact(&at.x),
            y: exact(&at.y),
        }
    }
}

impl Profile {
    fn point(&mut self, near: V2) -> Key {
        let name: Key = format!("p{}", self.points.len() + 1)
            .parse()
            .expect("point key");
        self.points.push(PlannedPoint {
            name: name.clone(),
            near,
        });
        name
    }

    fn fixed(&mut self, near: V2, x: Formula, y: Formula) -> Key {
        let point = self.point(near);
        self.rules.push(PlannedRule::Coordinates {
            point: point.clone(),
            x,
            y,
        });
        point
    }

    fn corner(&mut self, p: &DimPoint2) -> Key {
        self.fixed(p.value().into(), exact(&p.x), exact(&p.y))
    }

    pub fn rectangle(
        &mut self,
        center: impl Into<Center>,
        [width, height]: [Formula; 2],
    ) -> PlannedLoop {
        let center = center.into();
        let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
        PlannedLoop::Polygon(
            corners
                .into_iter()
                .map(|(x, y)| {
                    self.fixed(
                        center.near,
                        center.x.clone() + width.clone() * x,
                        center.y.clone() + height.clone() * y,
                    )
                })
                .collect(),
        )
    }

    pub fn circle(&mut self, center: impl Into<Center>, radius: Formula) -> PlannedLoop {
        let center = center.into();
        PlannedLoop::Circle {
            center: self.fixed(center.near, center.x, center.y),
            radius,
        }
    }

    fn solved(
        &mut self,
        sketch: &Arc<SketchRecipe>,
        shift: &DimPoint2,
        pins: &[Pin],
        sizes: &mut Dimensions,
    ) -> PlannedLoop {
        let group = self
            .groups
            .iter()
            .find(|(own, by, _)| Arc::ptr_eq(own, sketch) && by == shift);
        let row = |pin| {
            sketch
                .pins
                .iter()
                .position(|(p, _)| *p == pin)
                .expect("solved pin")
        };
        let outline = |keys: &[Key]| {
            PlannedLoop::UnorientedPolygon(pins.iter().map(|&p| keys[row(p)].clone()).collect())
        };
        if let Some((_, _, keys)) = group {
            return outline(keys);
        }
        let keys: Vec<_> = sketch
            .pins
            .iter()
            .map(|&(_, near)| self.point((near + shift.value()).into()))
            .collect();
        let key = |pin: &Pin| keys[row(*pin)].clone();
        for (index, rule) in sketch.rules.iter().enumerate() {
            self.rules.push(match rule {
                DimSketchRule::At(p, at) => {
                    let at = at.clone() + shift.clone();
                    PlannedRule::At {
                        point: key(p),
                        x: exact(&at.x),
                        y: exact(&at.y),
                    }
                }
                DimSketchRule::Horizontal(a, b) => PlannedRule::Horizontal {
                    a: key(a),
                    b: key(b),
                },
                DimSketchRule::Vertical(a, b) => PlannedRule::Vertical {
                    a: key(a),
                    b: key(b),
                },
                DimSketchRule::Distance(a, b, length) => PlannedRule::Distance {
                    a: key(a),
                    b: key(b),
                    length: sizes.size(&**sketch, &format!("distance_{index}"), length),
                },
                DimSketchRule::OnLine(p, [a, b]) => PlannedRule::OnLine {
                    point: key(p),
                    a: key(a),
                    b: key(b),
                },
                DimSketchRule::EqualLength([a, b], [c, d]) => PlannedRule::EqualLength {
                    a: key(a),
                    b: key(b),
                    c: key(c),
                    d: key(d),
                },
                DimSketchRule::Angle([a, b], [c, d], angle) => PlannedRule::Angle {
                    a: key(a),
                    b: key(b),
                    c: key(c),
                    d: key(d),
                    angle: sizes.size(&**sketch, &format!("angle_{index}"), angle),
                },
            });
        }
        let result = outline(&keys);
        self.groups.push((sketch.clone(), shift.clone(), keys));
        result
    }

    pub(super) fn outline(
        &mut self,
        recipe: &LoopRecipe,
        sizes: &mut Dimensions,
    ) -> Result<PlannedLoop> {
        let shift = &recipe.shift;
        let owner = &*recipe.outline;
        Ok(match owner {
            Outline::Rectangle(w, h) => {
                let sides = sizes.sides(owner, ["width", "height"], [w, h]);
                self.rectangle(shift, sides)
            }
            Outline::RoundedRectangle(w, h, r) => {
                // A capsule is a valid SDK loop but has no straight side between two arcs.
                if 2. * r.value().in_mm() >= w.value().in_mm().min(h.value().in_mm()) {
                    return Err(ParametricError::unsupported(
                        "rounded rectangle radius must be smaller than half of both sides",
                    ));
                }
                PlannedLoop::RoundedRectangle {
                    center: self.corner(shift),
                    width: sizes.size(owner, "width", w),
                    height: sizes.size(owner, "height", h),
                    radius: sizes.size(owner, "radius", r),
                }
            }
            Outline::Circle(r) => self.circle(shift, sizes.size(owner, "radius", r)),
            Outline::Polygon(vertices) => PlannedLoop::UnorientedPolygon(
                vertices
                    .iter()
                    .map(|p| self.corner(&(p.clone() + shift.clone())))
                    .collect(),
            ),
            Outline::Solved(sketch, pins) => self.solved(sketch, shift, pins, sizes),
            Outline::Profile(p) => PlannedLoop::Profile2d(p.lower(self, shift, sizes)?),
            Outline::Text(..) | Outline::Unsupported => {
                return Err(ParametricError::unsupported(
                    "drawing has no editable outline",
                ));
            }
        })
    }

    pub fn finish(self, outline: PlannedLoop, holes: Vec<PlannedLoop>) -> Result<PlannedSketch> {
        Ok(PlannedSketch::new(self.points, self.rules, outline, holes)?)
    }
}

impl LoopRecipe {
    pub(super) fn extent(&self, axis: V2, sizes: &mut Dimensions) -> Option<Formula> {
        let owner = &*self.outline;
        let distance = match owner {
            Outline::Rectangle(width, height) | Outline::RoundedRectangle(width, height, _) => {
                if axis.x != 0. {
                    sizes.size(owner, "width", width) / 2.
                } else {
                    sizes.size(owner, "height", height) / 2.
                }
            }
            Outline::Circle(radius) => sizes.size(owner, "radius", radius),
            Outline::Polygon(points) => {
                exact(&points.iter().map(|p| p.along(axis)).reduce(Dim::max)?)
            }
            Outline::Solved(..)
            | Outline::Profile(_)
            | Outline::Text(..)
            | Outline::Unsupported => return None,
        };
        Some(exact(&self.shift.along(axis)) + distance)
    }
}

impl DrawingRecipe {
    /// The same drawing seen from another origin, and how far that lies from the old one
    ///
    /// The rules of a solved sketch may leave it free to stay where its guesses are, and those are
    /// numbers. So where a formula moves one, the origin has to move with it
    pub(super) fn anchored(&self) -> Result<(DimPoint2, Self)> {
        let is_solved = |own: &&LoopRecipe| matches!(*own.outline, Outline::Solved(..));
        let is_driven = |own: &&LoopRecipe| own.shift.tag() != ScopeTag::Literal;
        let solved = || self.loops().filter(is_solved);
        let Some(origin) = solved().find(is_driven).map(|own| own.shift.clone()) else {
            return Ok((Point2::ORIGIN.into(), self.clone()));
        };
        if solved().any(|own| own.shift != origin) {
            return Err(ParametricError::unsupported(
                "a formula makes outlines of solved sketches move apart",
            ));
        }
        let seen = |own: &LoopRecipe| LoopRecipe {
            outline: own.outline.clone(),
            shift: own.shift.away_from(&origin),
        };
        let drawing = Self {
            outer: seen(&self.outer),
            holes: self.holes.iter().map(seen).collect(),
        };
        Ok((origin, drawing))
    }

    pub(super) fn sketch(&self, sizes: &mut Dimensions) -> Result<PlannedSketch> {
        let mut profile = Profile::default();
        let outer = profile.outline(&self.outer, sizes)?;
        let holes = self
            .holes
            .iter()
            .map(|hole| profile.outline(hole, sizes))
            .collect::<Result<_>>()?;
        profile.finish(outer, holes)
    }
}
