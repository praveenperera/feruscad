use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    Formula, Key, Parameters, PlannedLoop, PlannedPoint, PlannedRule, PlannedSketch,
};
use feruscad_kernel::V2;

use super::{DrawingRecipe, LoopRecipe, Outline, ParametricError, SketchRecipe};
use crate::{Pin, SketchRule};

type Result<T> = std::result::Result<T, ParametricError>;

#[derive(Default)]
pub(super) struct Dimensions {
    keys: BTreeMap<(*const (), String), Key>,
    formulas: Vec<(Key, Formula)>,
}

impl Dimensions {
    pub fn size<T>(&mut self, owner: &T, label: &str, value: f64) -> Formula {
        self.bind(owner, label, Formula::mm(value))
    }

    fn bind<T>(&mut self, owner: &T, label: &str, value: Formula) -> Formula {
        let id = (std::ptr::from_ref(owner).cast(), label.to_owned());
        let key = self.keys.entry(id).or_insert_with(|| {
            let key: Key = format!("d{}_{}", self.formulas.len() + 1, label)
                .parse()
                .expect("dimension key");
            self.formulas.push((key.clone(), value));
            key
        });
        Formula::of(key)
    }

    pub fn parameters(self) -> Result<Parameters> {
        Ok(Parameters::new(self.formulas)?)
    }
}

#[derive(Default)]
pub(super) struct Profile {
    points: Vec<PlannedPoint>,
    rules: Vec<PlannedRule>,
    groups: Vec<(Arc<SketchRecipe>, V2, Vec<Key>)>,
}

pub(super) struct Center {
    pub near: V2,
    pub x: Formula,
    pub y: Formula,
}

impl From<V2> for Center {
    fn from(near: V2) -> Self {
        Self {
            near,
            x: Formula::mm(near.x),
            y: Formula::mm(near.y),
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

    fn corner(&mut self, p: V2) -> Key {
        self.fixed(p, Formula::mm(p.x), Formula::mm(p.y))
    }

    pub fn rectangle(
        &mut self,
        center: impl Into<Center>,
        width: Formula,
        height: Formula,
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
        shift: V2,
        pins: &[Pin],
        sizes: &mut Dimensions,
    ) -> PlannedLoop {
        let group = self
            .groups
            .iter()
            .find(|(own, by, _)| Arc::ptr_eq(own, sketch) && *by == shift);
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
            .map(|&(_, near)| self.point(V2::from(near) + shift))
            .collect();
        let key = |pin| keys[row(pin)].clone();
        for (index, &rule) in sketch.rules.iter().enumerate() {
            self.rules.push(match rule {
                SketchRule::At(p, at) => {
                    let at = V2::from(at) + shift;
                    PlannedRule::At {
                        point: key(p),
                        x: Formula::mm(at.x),
                        y: Formula::mm(at.y),
                    }
                }
                SketchRule::Horizontal(a, b) => PlannedRule::Horizontal {
                    a: key(a),
                    b: key(b),
                },
                SketchRule::Vertical(a, b) => PlannedRule::Vertical {
                    a: key(a),
                    b: key(b),
                },
                SketchRule::Distance(a, b, length) => PlannedRule::Distance {
                    a: key(a),
                    b: key(b),
                    length: sizes.size(&**sketch, &format!("distance_{index}"), length.in_mm()),
                },
                SketchRule::OnLine(p, [a, b]) => PlannedRule::OnLine {
                    point: key(p),
                    a: key(a),
                    b: key(b),
                },
                SketchRule::EqualLength([a, b], [c, d]) => PlannedRule::EqualLength {
                    a: key(a),
                    b: key(b),
                    c: key(c),
                    d: key(d),
                },
                SketchRule::Angle([a, b], [c, d], angle) => PlannedRule::Angle {
                    a: key(a),
                    b: key(b),
                    c: key(c),
                    d: key(d),
                    angle: sizes.bind(
                        &**sketch,
                        &format!("angle_{index}"),
                        Formula::degrees(angle.in_degrees()),
                    ),
                },
            });
        }
        let result = outline(&keys);
        self.groups.push((sketch.clone(), shift, keys));
        result
    }

    fn outline(&mut self, recipe: &LoopRecipe, sizes: &mut Dimensions) -> Result<PlannedLoop> {
        let shift = recipe.shift;
        let owner = &*recipe.outline;
        Ok(match owner {
            Outline::Rectangle(w, h) => self.rectangle(
                shift,
                sizes.size(owner, "width", w.in_mm()),
                sizes.size(owner, "height", h.in_mm()),
            ),
            Outline::Circle(r) => self.circle(shift, sizes.size(owner, "radius", r.in_mm())),
            Outline::Polygon(vertices) => PlannedLoop::UnorientedPolygon(
                vertices.iter().map(|&p| self.corner(p + shift)).collect(),
            ),
            Outline::Solved(sketch, pins) => self.solved(sketch, shift, pins, sizes),
            Outline::Unsupported => {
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
            Outline::Rectangle(width, height) => {
                if axis.x != 0. {
                    sizes.size(owner, "width", width.in_mm()) / 2.
                } else {
                    sizes.size(owner, "height", height.in_mm()) / 2.
                }
            }
            Outline::Circle(radius) => sizes.size(owner, "radius", radius.in_mm()),
            Outline::Polygon(points) => {
                Formula::mm(points.iter().map(|p| p.dot(axis)).reduce(f64::max)?)
            }
            Outline::Solved(..) | Outline::Unsupported => return None,
        };
        Some(Formula::mm(self.shift.dot(axis)) + distance)
    }
}

impl DrawingRecipe {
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
