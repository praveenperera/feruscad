use std::{f64::consts::PI, sync::Arc};

use color_eyre::Result;
use feruscad_files::{FixedReason, History, Primitive, PrimitiveKind};
use feruscad_kernel::{
    Affine, BoxPosition, Color, CompressionSpec, Hand, LoftCourse, LoftOptions, Loop, ORIGIN,
    Painted, Placement, Profile, RingOptions, RoundOptions, Section, Solid, SpringEnds, SpringRise,
    SpringShape, SpringWire, ThreadOptions, ThreadSize, Tolerance, V3, block, compression_spring,
    cone, cylinder, loft_shaped, sphere, threaded_rod, torus, v3,
};
use feruscad_trig::{asin, cos, sin_cos};

pub(crate) struct Case {
    pub id: &'static str,
    pub shape: Painted,
    pub history: History,
    pub places: Vec<Placement>,
    pub analytic: Option<f64>,
}

impl Case {
    fn new(id: &'static str, shape: Shape, volume: Option<f64>) -> Self {
        Self {
            id,
            shape: shape.solid.painted(),
            history: shape.history,
            places: vec![Placement::STILL],
            analytic: volume,
        }
    }

    pub fn occurrences(&self) -> Result<Vec<Painted>> {
        self.places
            .iter()
            .map(|p| Ok(self.shape.moved(p.map())?))
            .collect()
    }

    pub fn colors(&self) -> Vec<Color> {
        let mut colors: Vec<_> = self
            .shape
            .triangle_colors()
            .iter()
            .flatten()
            .copied()
            .collect();
        colors.sort_unstable();
        colors.dedup();
        colors
    }

    pub fn label(&self, index: usize) -> String {
        if self.places.len() == 1 {
            self.id.into()
        } else {
            format!("{}-{}", self.id, index + 1)
        }
    }
}

// keep the construction and its FreeCAD history together, including intermediate tools
struct Shape {
    solid: Arc<Solid>,
    history: History,
}

impl Shape {
    fn primitive(kind: PrimitiveKind, place: Placement) -> Result<Self> {
        use PrimitiveKind::*;
        let round = RoundOptions::default();
        let solid = match kind {
            Block { size } => block(size, BoxPosition::Corner(ORIGIN))?,
            Cylinder { radius, height } => cylinder(radius, height, round)?,
            Cone {
                bottom,
                top,
                height,
            } => cone(bottom, top, height, round)?,
            Ball { radius } => sphere(radius, RingOptions::default())?,
            Ring { ring, tube } => torus(ring, tube, RingOptions::default())?,
        };
        Ok(Self {
            solid: Arc::new(solid.moved(place.map())?),
            history: History::primitive(Primitive { kind, place }),
        })
    }

    fn brick(size: V3, at: V3) -> Result<Self> {
        Self::primitive(PrimitiveKind::Block { size }, Placement::shift(at)?)
    }

    fn rod(radius: f64, height: f64, at: V3) -> Result<Self> {
        Self::primitive(
            PrimitiveKind::Cylinder { radius, height },
            Placement::shift(at)?,
        )
    }

    fn cut(&self, tool: &Self) -> Result<Self> {
        let solid = Arc::new(self.solid.cut(&tool.solid)?);
        let history = History::cut(
            &self.history,
            vec![tool.history.clone()],
            self.solid.bounds(),
            &solid,
        );
        Ok(Self { solid, history })
    }

    fn fixed(solid: Solid, operation: &'static str) -> Self {
        let solid = Arc::new(solid);
        let history = History::fixed(solid.clone(), FixedReason::Step(operation));
        Self { solid, history }
    }
}

// integrate the cone's horizontal chord over the circular transverse drill
// z = 23 + 0.8 sin(t) removes the square-root singularity at both endpoints
fn bore_volume() -> f64 {
    let step = PI / 4096.;
    (0..4096)
        .map(|i| {
            let t = (i as f64 + 0.5) * step - PI / 2.;
            let (sine, cosine) = sin_cos(t);
            let radius = (7. - 0.8 * sine) / 2.;
            let half = 0.8 * cosine;
            let rest = (radius * radius - half * half).sqrt();
            2. * (half * rest + radius * radius * asin(half / radius)) * half * step
        })
        .sum()
}

pub(crate) fn solids() -> Result<Vec<Case>> {
    let mut cases = Vec::new();
    let brick = || Shape::brick(v3(10., 8., 6.), ORIGIN);
    cases.push(Case::new("block", brick()?, Some(480.)));
    cases.push(Case::new(
        "cylinder",
        Shape::rod(3., 8., ORIGIN)?,
        Some(72. * PI),
    ));
    let plate = Shape::brick(v3(20., 16., 6.), ORIGIN)?;
    let through = plate.cut(&Shape::rod(2., 8., v3(5., 8., -1.))?)?;
    cases.push(Case::new(
        "drilled-plate",
        through.cut(&Shape::rod(2., 3., v3(15., 8., 4.))?)?,
        Some(1920. - 32. * PI),
    ));
    let slicer = Shape::primitive(
        PrimitiveKind::Block {
            size: v3(40., 40., 40.),
        },
        Placement::shift(v3(-20., -20., -20.))?.then(Placement::new(Affine::turn_x(25.))?),
    )?;
    cases.push(Case::new(
        "slanted",
        Shape::rod(5., 40., ORIGIN)?.cut(&slicer)?,
        Some(25. * PI * (40. - 20. / cos(25_f64.to_radians()))),
    ));
    let tip = |z| {
        Shape::primitive(
            PrimitiveKind::Cone {
                bottom: 5.,
                top: 0.,
                height: 10.,
            },
            Placement::shift(v3(0., 0., z))?,
        )
    };
    cases.push(Case::new("cone", tip(0.)?, Some(250. * PI / 3.)));
    let base = Shape::rod(5., 20., ORIGIN)?;
    let top = tip(20.)?;
    let solid = Arc::new(base.solid.union(&top.solid)?);
    let pin = Shape {
        history: History::join(vec![base.history, top.history], &solid),
        solid,
    };
    let drill = Shape::primitive(
        PrimitiveKind::Cylinder {
            radius: 0.8,
            height: 20.,
        },
        Placement::new(Affine::turn_x(-90.))?.then(Placement::shift(v3(0., -10., 23.))?),
    )?;
    cases.push(Case::new(
        "cone-tip-hole",
        pin.cut(&drill)?,
        Some(1750. * PI / 3. - bore_volume()),
    ));
    let ball = Shape::primitive(PrimitiveKind::Ball { radius: 5. }, Placement::STILL)?;
    let full = 500. * PI / 3.;
    let oct = ball.cut(&Shape::brick(v3(12., 12., 12.), ORIGIN)?)?;
    let quarter = ball.cut(&Shape::brick(v3(12., 12., 24.), v3(0., 0., -12.))?)?;
    let cavity = Shape::brick(v3(14., 14., 14.), v3(-7., -7., -7.))?.cut(&oct)?;
    cases.push(Case::new("sphere", ball, Some(full)));
    cases.push(Case::new("octant-cut", oct, Some(7. * full / 8.)));
    cases.push(Case::new("quarter-cut", quarter, Some(3. * full / 4.)));
    cases.push(Case::new("cavity", cavity, Some(2744. - 7. * full / 8.)));
    let hollow = Shape::brick(v3(10., 10., 10.), ORIGIN)?
        .cut(&Shape::brick(v3(6., 6., 6.), v3(2., 2., 2.))?)?;
    cases.push(Case::new("void", hollow, Some(784.)));
    cases.push(Case::new(
        "torus",
        Shape::primitive(PrimitiveKind::Ring { ring: 8., tube: 2. }, Placement::STILL)?,
        Some(64. * PI * PI),
    ));
    let mut pair = Case::new("bracket", brick()?, Some(960.));
    let part = pair.shape.solid();
    let first = *part.face_numbers().iter().next().unwrap();
    let triangles: Vec<_> = part
        .face_numbers()
        .numbered()
        .filter_map(|(t, &f)| (f == first).then_some(t))
        .collect();
    pair.shape = pair
        .shape
        .with_color("#123456".parse()?)
        .with_face_color(&part.choose_faces(&triangles)?, "#fa4080".parse()?)?;
    pair.places
        .push(Placement::new(Affine::turn_z(90.))?.then(Placement::shift(v3(30., 10., 2.))?));
    cases.push(pair);
    let rod = threaded_rod(
        ThreadSize {
            diameter: 8.,
            pitch: 1.5,
            length: 8.,
            clearance: 0.2,
        },
        &ThreadOptions {
            lead_in: false,
            ..Default::default()
        },
    )?;
    let spring = compression_spring(&CompressionSpec {
        wire: SpringWire::Round(1.2),
        coil: 10.,
        shape: SpringShape::Even,
        turns: 3.,
        rise: SpringRise::Length(16.),
        ends: SpringEnds::Open,
        hand: Hand::Right,
        tolerance: Tolerance::STANDARD,
    })?
    .solid()?;
    let sections = [8., 9.75, 10.5, 9.75, 8.]
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            Ok(Section::at_height(
                Profile::new(Loop::circle(r)?)?,
                i as f64 * 4.,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let loft = loft_shaped(
        &sections,
        &LoftOptions {
            course: LoftCourse::SMOOTH,
            ..Default::default()
        },
    )?;
    for (id, solid) in [("thread", rod), ("spring", spring), ("loft", loft)] {
        cases.push(Case::new(id, Shape::fixed(solid, id), None));
    }
    Ok(cases)
}
