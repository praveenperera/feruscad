//! The part under test: a 60 x 40 x 12 mm plate with a 10 mm hole and 3 mm round corners

use color_eyre::eyre::{Result, eyre};
use feruscad_kernel::{Affine2, Loop, Painted, Profile, RectanglePosition, Tolerance, extrude, v2};

use crate::recipe::{Along, Curve, CurveId, Outcome, Part, PointId, Recipe, Rule, Size, Sketch};

const WIDTH: f64 = 60.0;
const DEPTH: f64 = 40.0;
const HEIGHT: f64 = 12.0;
const BORE: f64 = 10.0;
const ROUND: f64 = 3.0;

/// A way to state the same plate as a timeline
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Round corners and hole drawn in one sketch, then one extrusion
    OneSketch,
    /// A plain block, and after the timeline marker a circle that is cut out
    CutAfterMarker,
    /// Sketch, extrusion, hole and fillet as four features, all in effect
    Features,
    /// The same four features with the timeline marker after the extrusion
    FeaturesAfterMarker,
}

impl Variant {
    /// All variants
    pub const ALL: [Self; 4] = [
        Self::OneSketch,
        Self::CutAfterMarker,
        Self::Features,
        Self::FeaturesAfterMarker,
    ];

    /// The name of its file without the ending
    pub fn name(self) -> &'static str {
        match self {
            Self::OneSketch => "one-sketch",
            Self::CutAfterMarker => "cut-after-marker",
            Self::Features => "features",
            Self::FeaturesAfterMarker => "features-after-marker",
        }
    }

    /// Volume in mm³ of the solid at the timeline marker, by formula
    pub fn volume(self) -> f64 {
        let block = WIDTH * DEPTH * HEIGHT;
        match self {
            Self::CutAfterMarker | Self::FeaturesAfterMarker => block,
            Self::OneSketch | Self::Features => {
                let corners = (4.0 - std::f64::consts::PI) * ROUND * ROUND * HEIGHT;
                block - corners - std::f64::consts::PI * BORE * BORE / 4.0 * HEIGHT
            }
        }
    }

    /// The solid at the timeline marker, from the geometry engine
    pub fn solid(self) -> Result<Painted> {
        let corner = RectanglePosition::Corner(v2(0.0, 0.0));
        let profile = match self {
            Self::CutAfterMarker | Self::FeaturesAfterMarker => {
                Loop::rectangle(WIDTH, DEPTH, corner)
                    .and_then(|outline| Profile::with_holes(outline, Vec::new()))
            }
            Self::OneSketch | Self::Features => {
                Loop::rounded_rectangle(WIDTH, DEPTH, ROUND, corner).and_then(|outline| {
                    let middle = Affine2::shift(WIDTH / 2.0, DEPTH / 2.0);
                    let bore = Loop::circle(BORE / 2.0)?.moved(middle)?;
                    Profile::with_holes(outline, vec![bore])
                })
            }
        };
        let solid = profile
            .and_then(|p| extrude(&p, HEIGHT, Tolerance::STANDARD))
            .map_err(|e| eyre!("the plate cannot be made: {e}"))?;
        Ok(solid.painted())
    }

    /// The recipe
    pub fn recipe(self) -> Result<Recipe> {
        match self {
            Self::OneSketch => one_sketch(),
            Self::CutAfterMarker => cut_after_marker(),
            Self::Features => features(false),
            Self::FeaturesAfterMarker => features(true),
        }
    }
}

fn one_sketch() -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let width = recipe.size("Width", Size::new(WIDTH)?);
    let depth = recipe.size("Depth", Size::new(DEPTH)?);
    let height = recipe.size("Height", Size::new(HEIGHT)?);
    let bore = recipe.size("HoleDiameter", Size::new(BORE)?);
    let from_left = recipe.size("HoleX", Size::new(WIDTH / 2.0)?);
    let from_front = recipe.size("HoleY", Size::new(DEPTH / 2.0)?);
    let round = recipe.size("CornerRadius", Size::new(ROUND)?);

    let mut s = Sketch::default();
    let (right, back) = (WIDTH - ROUND, DEPTH - ROUND);
    let ends = [
        [(ROUND, 0.0), (right, 0.0)],
        [(WIDTH, ROUND), (WIDTH, back)],
        [(right, DEPTH), (ROUND, DEPTH)],
        [(0.0, back), (0.0, ROUND)],
    ]
    .map(|line| line.map(|(x, y)| s.point(x, y)));
    let lines = ends.map(|[start, end]| s.curve(Curve::Line { start, end }));
    let centers = [(right, ROUND), (right, back), (ROUND, back), (ROUND, ROUND)];
    let mut arcs = Vec::new();
    for (i, (x, y)) in centers.into_iter().enumerate() {
        let next = (i + 1) % 4;
        let (start, end) = (ends[i][1], ends[next][0]);
        let center = s.point(x, y);
        let arc = s.curve(Curve::Arc { center, start, end });
        s.rules([
            Rule::Tangent {
                line: lines[i],
                arc,
                at: start,
            },
            Rule::Tangent {
                line: lines[next],
                arc,
                at: end,
            },
        ]);
        arcs.push(arc);
    }
    let middle = s.point(WIDTH / 2.0, DEPTH / 2.0);
    let radius = Size::new(BORE / 2.0)?;
    let circle = s.curve(Curve::Circle {
        center: middle,
        radius,
    });
    let [front, right, back, left] = lines;
    s.rules([
        Rule::Horizontal(front),
        Rule::Vertical(right),
        Rule::Horizontal(back),
        Rule::Vertical(left),
        Rule::Coincident(Part::Origin, Part::Curve(front)),
        Rule::Coincident(Part::Origin, Part::Curve(left)),
        Rule::SameRadius(arcs[0], arcs[1]),
        Rule::SameRadius(arcs[0], arcs[2]),
        Rule::SameRadius(arcs[0], arcs[3]),
        Rule::Radius(arcs[0], round),
        Rule::Diameter(circle, bore),
        Rule::Distance(
            Part::Curve(left),
            Part::Curve(right),
            Along::Shortest,
            width,
        ),
        Rule::Distance(
            Part::Curve(front),
            Part::Curve(back),
            Along::Shortest,
            depth,
        ),
        Rule::Distance(
            Part::Curve(left),
            Part::Point(middle),
            Along::Shortest,
            from_left,
        ),
        Rule::Distance(
            Part::Curve(front),
            Part::Point(middle),
            Along::Shortest,
            from_front,
        ),
    ]);
    let sketch = recipe.sketch(s);
    recipe.extrude(sketch, height, Outcome::NewBody);
    Ok(recipe)
}

/// A rectangle with a corner on the origin, and its corners
fn rectangle(recipe: &mut Recipe) -> Result<(Sketch, [PointId; 4])> {
    let width = recipe.size("Width", Size::new(WIDTH)?);
    let depth = recipe.size("Depth", Size::new(DEPTH)?);
    let mut s = Sketch::default();
    let corners =
        [(0.0, 0.0), (WIDTH, 0.0), (WIDTH, DEPTH), (0.0, DEPTH)].map(|(x, y)| s.point(x, y));
    let [front, right, back, left]: [CurveId; 4] = std::array::from_fn(|i| {
        s.curve(Curve::Line {
            start: corners[i],
            end: corners[(i + 1) % 4],
        })
    });
    s.rules([
        Rule::Horizontal(front),
        Rule::Vertical(right),
        Rule::Horizontal(back),
        Rule::Vertical(left),
        Rule::Coincident(Part::Origin, Part::Point(corners[0])),
        Rule::Distance(
            Part::Curve(left),
            Part::Curve(right),
            Along::Shortest,
            width,
        ),
        Rule::Distance(
            Part::Curve(front),
            Part::Curve(back),
            Along::Shortest,
            depth,
        ),
    ]);
    Ok((s, corners))
}

/// A point that two distances from the origin hold in the middle of the plate
fn middle(recipe: &mut Recipe) -> Result<(Sketch, PointId)> {
    let from_left = recipe.size("HoleX", Size::new(WIDTH / 2.0)?);
    let from_front = recipe.size("HoleY", Size::new(DEPTH / 2.0)?);
    let mut s = Sketch::default();
    let center = s.point(WIDTH / 2.0, DEPTH / 2.0);
    s.rules([
        Rule::Distance(Part::Origin, Part::Point(center), Along::X, from_left),
        Rule::Distance(Part::Origin, Part::Point(center), Along::Y, from_front),
    ]);
    Ok((s, center))
}

fn cut_after_marker() -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let (outline, _) = rectangle(&mut recipe)?;
    let height = recipe.size("Height", Size::new(HEIGHT)?);
    let outline = recipe.sketch(outline);
    recipe.extrude(outline, height, Outcome::NewBody);
    recipe.roll_back_the_rest();

    let (mut s, center) = middle(&mut recipe)?;
    let bore = recipe.size("HoleDiameter", Size::new(BORE)?);
    let radius = Size::new(BORE / 2.0)?;
    let circle = s.curve(Curve::Circle { center, radius });
    s.rules([Rule::Diameter(circle, bore)]);
    let circle = recipe.sketch(s);
    let through = recipe.size("HoleDepth", Size::new(HEIGHT)?);
    recipe.extrude(circle, through, Outcome::Cut);
    Ok(recipe)
}

fn features(is_rolled_back: bool) -> Result<Recipe> {
    let mut recipe = Recipe::default();
    let (outline, corners) = rectangle(&mut recipe)?;
    let height = recipe.size("Height", Size::new(HEIGHT)?);
    let outline = recipe.sketch(outline);
    let block = recipe.extrude(outline, height, Outcome::NewBody);
    if is_rolled_back {
        recipe.roll_back_the_rest();
    }
    let (s, center) = middle(&mut recipe)?;
    let point = recipe.sketch(s);
    let bore = recipe.size("HoleDiameter", Size::new(BORE)?);
    recipe.hole(point, center, bore);
    let round = recipe.size("CornerRadius", Size::new(ROUND)?);
    recipe.fillet(block, outline, corners, round);
    Ok(recipe)
}
