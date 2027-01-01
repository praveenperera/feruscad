//! The solids that one CADIR primitive states
//!
//! Export and import both go through [`Primitive`], so they agree about what a primitive means in
//! FerusCAD.
use super::{
    export, import,
    size::{Equations, Size, Sum, Unwritten},
};
use cadmpeg_ir::{
    design::{
        construction::{Construction, FrameValue, kinds},
        dimension::Dimension,
        names::CodecName,
        ops::{
            shared::RadialDimension,
            swept::{Primitive as Written, PrimitiveShape},
        },
        options::{BodyForm, Boolean, NativeOption, NativeOptions, SolidOutput},
    },
    math::Point3,
    scalar::{NonNegativeLength, PositiveLength},
    units::{FinitePoint3, UnitVector3},
};
use feruscad_files::parametric::{
    CardinalAxis, FirstWork, Formula, Key, Parameters, PlannedDirection, PlannedLoop, PlannedPlane,
    PlannedPoint, PlannedRule, PlannedShape, PlannedSketch, StepOrigin,
};
use feruscad_kernel::{PlaneName, v2};

/// Names the sketch points of a box or a cylinder that do not have the names of an import
fn points_name() -> CodecName {
    cadmpeg_ir::codec_name!("feruscad:points")
}

/// A box, cylinder, cone, ball or ring that stands upright at a fixed place of its part
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Primitive {
    at: [f64; 3],
    shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// From its lowest corner, with the corners of its base counterclockwise from there
    Box {
        size: [Size; 3],
        corners: [Key; 4],
    },
    Cylinder {
        radius: Size,
        height: Size,
        center: Key,
    },
    Cone {
        radii: [Size; 2],
        height: Size,
    },
    Ball {
        radius: Size,
    },
    Ring {
        radii: [Size; 2],
    },
}

/// Reads the sizes of one step, and the operands that the step requires to be above zero
struct Reader<'a> {
    equations: &'a Equations<'a>,
    guarded: Vec<Sum>,
    positive: Vec<Sum>,
}

impl Reader<'_> {
    fn sum(&mut self, formula: &Formula) -> Option<Sum> {
        self.equations.sum(formula, &mut self.guarded)
    }

    fn number(&mut self, formula: &Formula) -> Option<f64> {
        self.sum(formula)?.number()
    }

    /// A size that CADIR lets be zero
    fn size(&mut self, formula: &Formula) -> Option<Size> {
        let sum = self.sum(formula)?;
        self.equations.named(&sum, [formula])
    }

    /// A size that is above zero in CADIR
    fn positive(&mut self, formula: &Formula) -> Option<Size> {
        let sum = self.sum(formula)?;
        let size = self.equations.named(&sum, [formula])?;
        self.positive.push(sum);
        Some(size)
    }

    /// Whether CADIR requires everything that the step does
    fn keeps_guards(&self) -> bool {
        self.guarded.iter().all(|own| self.positive.contains(own))
    }

    /// The fixed origin of a plane that has the axes of the part
    fn level(&mut self, plane: &PlannedPlane) -> Option<[f64; 3]> {
        match plane {
            PlannedPlane::Canonical {
                plane: PlaneName::Xy,
                offset,
            } => {
                let z = offset.as_ref().map_or(Some(0.), |z| self.number(z))?;
                Some([0., 0., z])
            }
            PlannedPlane::Canonical { .. } => None,
            PlannedPlane::Facing(own) => {
                let is_level = self.points_along(&own.normal, CardinalAxis::PosZ)
                    && own
                        .x
                        .as_ref()
                        .is_none_or(|x| self.points_along(x, CardinalAxis::PosX));
                is_level.then_some(())?;
                self.place(&own.origin)
            }
            PlannedPlane::Axial { origin, normal } => {
                self.points_along(normal, CardinalAxis::PosZ)
                    .then_some(())?;
                self.place(origin)
            }
        }
    }

    fn place(&mut self, at: &[Formula; 3]) -> Option<[f64; 3]> {
        let [x, y, z] = at;
        Some([self.number(x)?, self.number(y)?, self.number(z)?])
    }

    fn points_along(&mut self, direction: &PlannedDirection, axis: CardinalAxis) -> bool {
        match direction {
            PlannedDirection::Cardinal(own) => *own == axis,
            PlannedDirection::Vector(to) => self.place(to).is_some_and(|[x, y, z]| match axis {
                CardinalAxis::PosX => x > 0. && y == 0. && z == 0.,
                CardinalAxis::PosZ => x == 0. && y == 0. && z > 0.,
                _ => false,
            }),
        }
    }

    fn pad(
        &mut self,
        on: &PlannedPlane,
        sketch: &PlannedSketch,
        height: &Formula,
    ) -> Option<Primitive> {
        sketch.holes().is_empty().then_some(())?;
        let [x, y, z] = self.level(on)?;
        let height = self.positive(height)?;
        let (shift, shape) = match sketch.outline() {
            PlannedLoop::Circle { center, radius } => {
                let [PlannedRule::Coordinates { point, x, y } | PlannedRule::At { point, x, y }] =
                    sketch.rules()
                else {
                    return None;
                };
                (point == center && sketch.points().len() == 1).then_some(())?;
                let shape = Shape::Cylinder {
                    radius: self.positive(radius)?,
                    height,
                    center: center.clone(),
                };
                ([self.number(x)?, self.number(y)?], shape)
            }
            PlannedLoop::Polygon(corners) | PlannedLoop::UnorientedPolygon(corners)
                if !matches!(on, PlannedPlane::Axial { .. }) =>
            {
                let corners: [Key; 4] = corners.clone().try_into().ok()?;
                let (shift, [width, depth]) = self.rectangle(&corners, sketch)?;
                let size = [width, depth, height];
                (shift, Shape::Box { size, corners })
            }
            _ => return None,
        };
        Some(Primitive {
            at: [x + shift[0], y + shift[1], z],
            shape,
        })
    }

    /// The lowest corner and the sides of a rectangle that starts there, along the axes of the sketch
    fn rectangle(
        &mut self,
        corners: &[Key; 4],
        sketch: &PlannedSketch,
    ) -> Option<([f64; 2], [Size; 2])> {
        (sketch.points().len() == 4).then_some(())?;
        let mut places = [const { None }; 4];
        let mut written: [Vec<&Formula>; 2] = Default::default();
        let mut others = Vec::new();
        for rule in sketch.rules() {
            match rule {
                PlannedRule::Coordinates { point, x, y } | PlannedRule::At { point, x, y } => {
                    let row = corners.iter().position(|own| own == point)?;
                    let place = [self.sum(x)?, self.sum(y)?];
                    places[row].replace(place).is_none().then_some(())?;
                    written[0].push(x);
                    written[1].push(y);
                }
                other => others.push(other),
            }
        }
        let [Some(low), Some([x, y]), Some(high), Some(last)] = places else {
            return None;
        };
        let is_upright = y == low[1] && high[0] == x && high[1] == last[1] && last[0] == low[0];
        is_upright.then_some(())?;
        let mut sides = [x.minus(&low[0]), last[1].clone().minus(&low[1])];
        let starts_low = (sides.iter())
            .all(|side| (self.equations.value(side)).is_some_and(|length| length >= 0.));
        starts_low.then_some(())?;

        // the other rules have to follow from the corners
        for rule in others {
            let row = |name: &Key| corners.iter().position(|own| own == name);
            let side = |a: &Key, b: &Key| match [row(a)?, row(b)?] {
                [0, 1] | [1, 0] | [2, 3] | [3, 2] => Some(0),
                [1, 2] | [2, 1] | [0, 3] | [3, 0] => Some(1),
                _ => None,
            };
            match rule {
                PlannedRule::Horizontal { a, b } if side(a, b)? == 0 => {}
                PlannedRule::Vertical { a, b } if side(a, b)? == 1 => {}
                PlannedRule::Distance { a, b, length } => {
                    let axis = side(a, b)?;
                    let length_of_side = self.sum(length)?;
                    written[axis].push(length);
                    match (length_of_side.number(), sides[axis].number()) {
                        // the corners round a fixed side, and the rule has it as it was written
                        (Some(own), Some(found)) if (own - found).abs() <= 1e-9 => {
                            sides[axis] = length_of_side;
                        }
                        _ if length_of_side == sides[axis] => {}
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        let [width, depth] = &sides;
        let size = [
            self.equations.named(width, written[0].iter().copied())?,
            self.equations.named(depth, written[1].iter().copied())?,
        ];
        self.positive.extend(sides);
        Some(([low[0].number()?, low[1].number()?], size))
    }
}

impl Primitive {
    /// The primitive that says the same as the first step of a body
    pub(super) fn of(work: &FirstWork, equations: &Equations<'_>) -> Option<Self> {
        let mut read = Reader {
            equations,
            guarded: Vec::new(),
            positive: Vec::new(),
        };
        let own = match work {
            FirstWork::Pad {
                on,
                sketch,
                height,
                origin: _,
            } => read.pad(on, sketch, height)?,
            FirstWork::Shape(PlannedShape::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            }) => Self {
                at: read.level(on)?,
                shape: Shape::Cone {
                    radii: [read.size(bottom_radius)?, read.size(top_radius)?],
                    height: read.positive(height)?,
                },
            },
            FirstWork::Shape(PlannedShape::Sphere { center, radius }) => Self {
                at: read.place(center)?,
                shape: Shape::Ball {
                    radius: read.positive(radius)?,
                },
            },
            FirstWork::Shape(PlannedShape::Torus {
                on,
                major_radius,
                minor_radius,
            }) => Self {
                at: read.level(on)?,
                shape: Shape::Ring {
                    radii: [read.positive(major_radius)?, read.positive(minor_radius)?],
                },
            },
            _ => return None,
        };
        read.keeps_guards().then_some(own)
    }

    /// The first step that makes the primitive
    pub(super) fn work(&self) -> Option<FirstWork> {
        // a pad also takes a height below zero, and a drawing a side, but a CADIR size is above it
        let above_zero = |size: &Size| match size {
            Size::Number(value) => Formula::mm(*value),
            Size::Parameter(_) | Size::Negated(_) => size.formula(Formula::mm).positive_length(),
        };
        let size = |size: &Size| size.formula(Formula::mm);
        let [x, y, z] = self.at;
        let ground = if z == 0. {
            PlannedPlane::xy()
        } else {
            PlannedPlane::xy_offset(Formula::mm(z))
        };
        let upright = || {
            if self.at == [0.; 3] {
                PlannedPlane::xy()
            } else {
                let up = PlannedDirection::Cardinal(CardinalAxis::PosZ);
                PlannedPlane::facing(self.at.map(Formula::mm), up)
            }
        };
        Some(match &self.shape {
            Shape::Box {
                size: [width, depth, height],
                corners,
            } => {
                let far = |low: f64, side: &Size| {
                    if low == 0. {
                        above_zero(side)
                    } else {
                        Formula::mm(low) + above_zero(side)
                    }
                };
                let [left, near] = [x, y].map(Formula::mm);
                let [right, back] = [far(x, width), far(y, depth)];
                let places = [
                    [left.clone(), near.clone()],
                    [right.clone(), near],
                    [right, back.clone()],
                    [left, back],
                ];
                let places = corners.iter().cloned().zip(places).collect();
                let outline = PlannedLoop::Polygon(corners.to_vec());
                // a corner away from zero rounds, so the side also stands there as it was written
                let [low, beside, _, above] = corners;
                let sides = [(x, width, beside), (y, depth, above)]
                    .into_iter()
                    .filter_map(|(from, side, to)| match side {
                        Size::Number(length) if from != 0. => Some(PlannedRule::Distance {
                            a: low.clone(),
                            b: to.clone(),
                            length: Formula::mm(*length),
                        }),
                        _ => None,
                    })
                    .collect();
                pad(ground, places, sides, outline, above_zero(height))?
            }
            Shape::Cylinder {
                radius,
                height,
                center,
            } => {
                let outline = PlannedLoop::Circle {
                    center: center.clone(),
                    radius: size(radius),
                };
                let places = vec![(center.clone(), [x, y].map(Formula::mm))];
                pad(ground, places, vec![], outline, above_zero(height))?
            }
            Shape::Cone {
                radii: [bottom, top],
                height,
            } => FirstWork::Shape(PlannedShape::Cone {
                on: upright(),
                bottom_radius: size(bottom),
                top_radius: size(top),
                height: size(height),
            }),
            Shape::Ball { radius } => FirstWork::Shape(PlannedShape::Sphere {
                center: self.at.map(Formula::mm),
                radius: size(radius),
            }),
            Shape::Ring {
                radii: [ring, tube],
            } => FirstWork::Shape(PlannedShape::Torus {
                on: upright(),
                major_radius: size(ring),
                minor_radius: size(tube),
            }),
        })
    }

    pub(super) fn write(
        &self,
        parameters: &Parameters,
        ids: &export::Params,
    ) -> Result<Written, Unwritten> {
        let positive = |size: &Size| size.write(parameters, ids, PositiveLength::new);
        let radius = |size| Ok(RadialDimension::Radius(positive(size)?));
        let shape = match &self.shape {
            Shape::Box {
                size: [width, depth, height],
                corners: _,
            } => PrimitiveShape::Box {
                size: [
                    Some(positive(width)?),
                    Some(positive(depth)?),
                    Some(positive(height)?),
                ],
            },
            Shape::Cylinder {
                radius: own,
                height,
                center: _,
            } => PrimitiveShape::Cylinder {
                radius: Some(radius(own)?),
                height: Some(positive(height)?),
                angle: None,
            },
            Shape::Cone {
                radii: [bottom, top],
                height,
            } => {
                let radius = |size: &Size| {
                    let radius = size.write(parameters, ids, NonNegativeLength::new)?;
                    Ok(RadialDimension::Radius(radius))
                };
                PrimitiveShape::Cone {
                    radii: [Some(radius(bottom)?), Some(radius(top)?)],
                    height: Some(positive(height)?),
                    angle: None,
                }
            }
            Shape::Ball { radius: own } => PrimitiveShape::Sphere {
                radius: Some(radius(own)?),
                latitudes: None,
                longitude: None,
            },
            Shape::Ring {
                radii: [ring, tube],
            } => PrimitiveShape::Torus {
                radii: [Some(radius(ring)?), Some(radius(tube)?)],
                latitudes: None,
                longitude: None,
            },
        };
        let placement = if self.at == [0.; 3] {
            None
        } else {
            let [x, y, z] = self.at;
            let origin = FinitePoint3::new(Point3::new(x, y, z)).ok_or(Unwritten::OutOfRange)?;
            Some(Construction::new(
                vec![],
                Some(FrameValue {
                    origin,
                    x_axis: UnitVector3::X_AXIS,
                    y_axis: UnitVector3::Y_AXIS,
                    z_axis: UnitVector3::Z_AXIS,
                }),
            ))
        };
        let mut native_options = NativeOptions::new();
        let names = self.shape.points();
        if !names.iter().eq(default_points(names.len()).iter()) {
            let names = names.iter().map(|name| NativeOption::text(name.as_str()));
            native_options.insert(points_name(), NativeOption::List(names.collect()));
        }
        Ok(Written {
            shape,
            placement,
            output: SolidOutput {
                body: Some(BodyForm::Solid),
                boolean: Some(Boolean::NewBody),
            },
            native_options,
            source_settings: Default::default(),
        })
    }

    /// The primitive of a CADIR operation that makes one whole solid
    pub(super) fn read(own: &Written, ids: &import::Params) -> Option<Self> {
        let Written {
            shape,
            placement,
            output: SolidOutput { body, boolean },
            native_options,
            source_settings,
        } = own;
        let is_whole = *body == Some(BodyForm::Solid)
            && *boolean == Some(Boolean::NewBody)
            && source_settings.is_empty();
        is_whole.then_some(())?;
        let length = |own: &Dimension<PositiveLength>| Size::read(own, ids, |v| v.get());
        let mut names = Vec::new();
        for (name, option) in native_options {
            (*name == points_name()).then_some(())?;
            names = point_names(option)?;
        }
        let mut points = |count: usize| {
            let own = std::mem::take(&mut names);
            if own.is_empty() {
                Some(default_points(count))
            } else {
                (own.len() == count).then_some(own)
            }
        };
        let shape = match shape {
            PrimitiveShape::Box {
                size: [Some(width), Some(depth), Some(height)],
            } => Shape::Box {
                size: [length(width)?, length(depth)?, length(height)?],
                corners: points(4)?.try_into().ok()?,
            },
            PrimitiveShape::Cylinder {
                radius: Some(RadialDimension::Radius(radius)),
                height: Some(height),
                angle: None,
            } => Shape::Cylinder {
                radius: length(radius)?,
                height: length(height)?,
                center: points(1)?.pop()?,
            },
            PrimitiveShape::Cone {
                radii:
                    [
                        Some(RadialDimension::Radius(bottom)),
                        Some(RadialDimension::Radius(top)),
                    ],
                height: Some(height),
                angle: None,
            } => {
                let radius = |own: &Dimension<NonNegativeLength>| Size::read(own, ids, |v| v.get());
                Shape::Cone {
                    radii: [radius(bottom)?, radius(top)?],
                    height: length(height)?,
                }
            }
            PrimitiveShape::Sphere {
                radius: Some(RadialDimension::Radius(radius)),
                latitudes: None,
                longitude: None,
            } => Shape::Ball {
                radius: length(radius)?,
            },
            PrimitiveShape::Torus {
                radii:
                    [
                        Some(RadialDimension::Radius(ring)),
                        Some(RadialDimension::Radius(tube)),
                    ],
                latitudes: None,
                longitude: None,
            } => Shape::Ring {
                radii: [length(ring)?, length(tube)?],
            },
            _ => return None,
        };
        names.is_empty().then_some(())?;
        let at = match placement {
            None => [0.; 3],
            Some(placement) => level_origin(placement)?,
        };
        Some(Self { at, shape })
    }
}

impl Shape {
    fn points(&self) -> &[Key] {
        match self {
            Self::Box { corners, .. } => corners,
            Self::Cylinder { center, .. } => std::slice::from_ref(center),
            Self::Cone { .. } | Self::Ball { .. } | Self::Ring { .. } => &[],
        }
    }
}

/// The names that an import gives to the points of a drawing without names of its own
fn default_points(count: usize) -> Vec<Key> {
    let name = |row| match count {
        1 => "Center".to_owned(),
        _ => format!("Corner{row}"),
    };
    (0..count)
        .map(|row| name(row).parse().expect("a plain key"))
        .collect()
}

fn point_names(option: &NativeOption) -> Option<Vec<Key>> {
    let NativeOption::List(names) = option else {
        return None;
    };
    (names.iter())
        .map(|name| match name {
            NativeOption::Text(Dimension::Literal(name)) => name.as_str().parse().ok(),
            _ => None,
        })
        .collect()
}

/// Where a frame with the axes of the part stands, if no reference can move it
fn level_origin(placement: &Construction<kinds::Frame>) -> Option<[f64; 3]> {
    placement.inputs.is_empty().then_some(())?;
    let frame = placement.built_from_value()?;
    let axes = [frame.x_axis, frame.y_axis, frame.z_axis];
    let is_level = axes
        == [
            UnitVector3::X_AXIS,
            UnitVector3::Y_AXIS,
            UnitVector3::Z_AXIS,
        ];
    is_level.then(|| frame.origin.coordinates().map(|own| own.get()))
}

fn pad(
    on: PlannedPlane,
    places: Vec<(Key, [Formula; 2])>,
    others: Vec<PlannedRule>,
    outline: PlannedLoop,
    height: Formula,
) -> Option<FirstWork> {
    let points = (places.iter())
        .map(|(name, _)| PlannedPoint {
            name: name.clone(),
            near: v2(0., 0.),
        })
        .collect();
    let rules = (places.into_iter())
        .map(|(point, [x, y])| PlannedRule::Coordinates { point, x, y })
        .chain(others)
        .collect();
    Some(FirstWork::Pad {
        on,
        sketch: PlannedSketch::new(points, rules, outline, vec![]).ok()?,
        height,
        origin: StepOrigin::Authored,
    })
}
