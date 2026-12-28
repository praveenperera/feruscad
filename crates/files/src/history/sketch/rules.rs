//! The rules between the elements of a sketch, found from the drawing

use std::f64::consts::FRAC_PI_2;
use std::ops::Range;

use feruscad_kernel::V2;
use feruscad_kernel::trig::{atan2, sin_cos};

use super::freedom::{Held, Row};
use super::{Drawn, Element, SAME, SMOOTH, Spot};
use crate::history::Origin;

/// How far a place may be off a rule of the drawing that nobody has written down, in mm. More than
/// the rounding of a turn, and much less than anybody means
const MEANT: f64 = 1e-7;

/// An axis of the sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SketchAxis {
    X,
    Y,
}

/// A place that a rule is about
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// The origin of the sketch
    Origin,
    /// A place on an element, by its number
    On(usize, Spot),
}

/// What has to hold in a sketch. Sizes are in mm and above zero
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Rule {
    Coincident(Subject, Subject),
    /// Both elements meet there and go on smoothly
    Tangent {
        first: (usize, Spot),
        second: (usize, Spot),
        /// The number in which FreeCAD keeps whether both run the same way
        angle: f64,
    },
    Horizontal(usize),
    Vertical(usize),
    /// The lengths of two lines or the radii of two circles are the same
    Equal(usize, usize),
    /// The origin is halfway between both places
    AroundOrigin([(usize, Spot); 2]),
    /// The axis is halfway between both places
    AcrossAxis([(usize, Spot); 2], SketchAxis),
    OnAxis((usize, Spot), SketchAxis),
    /// The element keeps its shape and its place
    Block(usize),
    /// From the first place to the second one along x
    DistanceX(Subject, Subject, f64),
    DistanceY(Subject, Subject, f64),
    /// How long a line is
    Length(usize, f64),
    /// The way of a line, counterclockwise from the x axis in radians
    Angle(usize, f64),
    /// The size of an arc
    Radius(usize, f64),
    /// The size of a circle, as a drill has it
    Diameter(usize, f64),
}

/// A rule with where the knowledge about it comes from
///
/// A drawing says where its lines are and how wide its circles are. That two circles are equally wide
/// on purpose, or that a line has to stay level, is a guess, however exact the numbers are
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ruled {
    pub(crate) rule: Rule,
    pub(crate) origin: Origin,
}

impl Rule {
    /// The word for it in a feature graph and in the names of FreeCAD
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Coincident(..) => "coincident",
            Self::Tangent { .. } => "tangent",
            Self::Horizontal(_) => "horizontal",
            Self::Vertical(_) => "vertical",
            Self::Equal(..) => "equal",
            Self::AroundOrigin(_) | Self::AcrossAxis(..) => "symmetric",
            Self::OnAxis(..) => "on_axis",
            Self::Block(_) => "block",
            Self::DistanceX(..) => "distance_x",
            Self::DistanceY(..) => "distance_y",
            Self::Length(..) => "length",
            Self::Angle(..) => "angle",
            Self::Radius(..) => "radius",
            Self::Diameter(..) => "diameter",
        }
    }
}

/// The numbers of the elements, one after the other
///
/// A line has both of its ends, a circle its center and radius, and an arc also both of its angles.
/// An angle counts in mm along the arc, so that all numbers have about the same weight
struct Numbers<'a> {
    all: &'a [Drawn],
    first: Vec<usize>,
    count: usize,
}

impl<'a> Numbers<'a> {
    fn of(all: &'a [Drawn]) -> Self {
        let mut count = 0;
        let first = all.iter().map(|own| {
            let first = count;
            count += own.element.numbers();
            first
        });
        Self {
            first: first.collect(),
            all,
            count,
        }
    }

    /// How the x and the y of a place change
    fn place(&self, (i, spot): (usize, Spot)) -> [Row; 2] {
        let n = self.first[i];
        let own = |x: usize| [Row::of([(n + x, 1.0)]), Row::of([(n + x + 1, 1.0)])];
        match (&self.all[i].element, spot) {
            (Element::Line { .. }, Spot::Start) => own(0),
            (Element::Line { .. }, Spot::End) => own(2),
            (Element::Line { .. }, Spot::Middle) => {
                let ([ax, ay], [bx, by]) = (own(0), own(2));
                [ax.plus(&bx, 1.0).times(0.5), ay.plus(&by, 1.0).times(0.5)]
            }
            (Element::Circle { .. }, _) | (Element::Arc { .. }, Spot::Middle) => own(0),
            (Element::Arc { from, .. }, Spot::Start) => Self::round(n, n + 3, *from),
            (Element::Arc { to, .. }, Spot::End) => Self::round(n, n + 4, *to),
            (Element::Spline(_), _) => [Row::default(), Row::default()],
        }
    }

    /// The end of an arc at an angle, which has the number `turn`
    fn round(n: usize, turn: usize, angle: f64) -> [Row; 2] {
        let (s, c) = sin_cos(angle);
        [
            Row::of([(n, 1.0), (n + 2, c), (turn, -s)]),
            Row::of([(n + 1, 1.0), (n + 2, s), (turn, c)]),
        ]
    }

    fn subject(&self, subject: Subject) -> [Row; 2] {
        match subject {
            Subject::Origin => [Row::default(), Row::default()],
            Subject::On(i, spot) => self.place((i, spot)),
        }
    }

    fn apart(&self, a: Subject, b: Subject) -> [Row; 2] {
        let ([ax, ay], [bx, by]) = (self.subject(a), self.subject(b));
        [bx.plus(&ax, -1.0), by.plus(&ay, -1.0)]
    }

    /// How the direction of an element changes at one of its ends
    fn heading(&self, (i, spot): (usize, Spot)) -> Row {
        let n = self.first[i];
        match (&self.all[i].element, spot) {
            (Element::Line { from, to }, _) => {
                let way = self.all[i].element.heading(spot).left();
                let share = 1.0 / from.distance_to(*to);
                let [x, y] = self.apart(Subject::On(i, Spot::Start), Subject::On(i, Spot::End));
                x.times(way.x * share).plus(&y, way.y * share)
            }
            (Element::Arc { radius, .. }, Spot::Start) => Row::of([(n + 3, 1.0 / radius)]),
            (Element::Arc { radius, .. }, _) => Row::of([(n + 4, 1.0 / radius)]),
            (Element::Circle { .. } | Element::Spline(_), _) => Row::default(),
        }
    }

    fn size(&self, i: usize) -> Row {
        match self.all[i].element {
            Element::Circle { .. } | Element::Arc { .. } => Row::of([(self.first[i] + 2, 1.0)]),
            Element::Line { .. } => {
                let way = self.all[i].element.heading(Spot::Start);
                let [x, y] = self.apart(Subject::On(i, Spot::Start), Subject::On(i, Spot::End));
                x.times(way.x).plus(&y, way.y)
            }
            Element::Spline(_) => Row::default(),
        }
    }

    /// The equations of a rule
    fn rows(&self, rule: Rule) -> Vec<Row> {
        let both = |pair: [(usize, Spot); 2]| pair.map(|own| self.place(own));
        match rule {
            Rule::Coincident(a, b) => self.apart(a, b).into(),
            Rule::Tangent { first, second, .. } => {
                let [x, y] = self.apart(Subject::On(first.0, first.1), {
                    Subject::On(second.0, second.1)
                });
                let turn = self.heading(second).plus(&self.heading(first), -1.0);
                vec![x, y, turn]
            }
            Rule::Horizontal(i) => {
                let [_, y] = self.apart(Subject::On(i, Spot::Start), Subject::On(i, Spot::End));
                vec![y]
            }
            Rule::Vertical(i) => {
                let [x, _] = self.apart(Subject::On(i, Spot::Start), Subject::On(i, Spot::End));
                vec![x]
            }
            Rule::Equal(a, b) => vec![self.size(a).plus(&self.size(b), -1.0)],
            Rule::AroundOrigin(pair) => {
                let [[ax, ay], [bx, by]] = both(pair);
                vec![ax.plus(&bx, 1.0), ay.plus(&by, 1.0)]
            }
            Rule::AcrossAxis(pair, axis) => {
                let [[ax, ay], [bx, by]] = both(pair);
                match axis {
                    SketchAxis::X => vec![ax.plus(&bx, -1.0), ay.plus(&by, 1.0)],
                    SketchAxis::Y => vec![ax.plus(&bx, 1.0), ay.plus(&by, -1.0)],
                }
            }
            Rule::OnAxis(own, axis) => {
                let [x, y] = self.place(own);
                match axis {
                    SketchAxis::X => vec![y],
                    SketchAxis::Y => vec![x],
                }
            }
            Rule::Block(_) => Vec::new(),
            Rule::DistanceX(a, b, _) => vec![self.apart(a, b)[0].clone()],
            Rule::DistanceY(a, b, _) => vec![self.apart(a, b)[1].clone()],
            Rule::Length(i, _) => vec![self.size(i)],
            Rule::Angle(i, _) => vec![self.heading((i, Spot::Start))],
            Rule::Radius(i, _) | Rule::Diameter(i, _) => vec![self.size(i)],
        }
    }
}

// FreeCAD rejects redundant equations, including implied point coordinates
pub(crate) fn independent(
    all: &[Drawn],
    rules: impl IntoIterator<Item = Rule>,
) -> (Vec<bool>, usize) {
    let numbers = Numbers::of(all);
    let mut held = Held::default();
    let accepted = rules
        .into_iter()
        .map(|rule| held.take(&numbers.rows(rule)))
        .collect();
    (accepted, numbers.count - held.count())
}

/// Collects rules, and leaves out each one that others make true already
struct Finder<'a> {
    all: &'a [Drawn],
    numbers: Numbers<'a>,
    held: Held,
    rules: Vec<Ruled>,
}

/// The rules of a sketch, and in how many ways its elements can still move
pub(super) fn rules_of(all: &[Drawn], loops: &[Range<usize>]) -> (Vec<Ruled>, usize) {
    let mut own = Finder {
        numbers: Numbers::of(all),
        all,
        held: Held::default(),
        rules: Vec::new(),
    };
    own.fix_splines();
    loops.iter().for_each(|range| own.join(range.clone()));
    own.level();
    own.middles();
    if let Some(outline) = loops.first() {
        own.halves(outline.clone());
    }
    own.radii(loops);
    if let Some(outline) = loops.first() {
        own.extent(outline.clone());
    }
    own.sides();
    own.places();
    let freedom = own.numbers.count - own.held.count();
    (own.rules, freedom)
}

impl Finder<'_> {
    fn is_done(&self) -> bool {
        self.held.count() == self.numbers.count
    }

    /// Adds a rule that the drawing itself says, unless it says nothing new
    fn say(&mut self, rule: Rule) -> bool {
        self.add(rule, Origin::Authored)
    }

    /// Adds a rule that the drawing only looks like
    fn guess(&mut self, rule: Rule) -> bool {
        self.add(rule, Origin::Inferred)
    }

    /// Adds one of several sizes that would all say the same, so the choice means nothing
    fn choose(&mut self, rule: Rule) -> bool {
        self.add(rule, Origin::Generated)
    }

    fn add(&mut self, rule: Rule, origin: Origin) -> bool {
        let is_new = !self.is_done() && self.held.take(&self.numbers.rows(rule));
        if is_new {
            self.rules.push(Ruled { rule, origin });
        }
        is_new
    }

    fn at(&self, (i, spot): (usize, Spot)) -> V2 {
        self.all[i].element.place(spot)
    }

    /// The number and the center of every circle, and of every arc if `arcs` count too
    fn round(&self, arcs: bool) -> Vec<(usize, V2)> {
        let own = self.all.iter().enumerate();
        own.filter_map(|(i, own)| match own.element {
            Element::Circle { center, .. } => Some((i, center)),
            Element::Arc { center, .. } if arcs => Some((i, center)),
            _ => None,
        })
        .collect()
    }

    fn fix_splines(&mut self) {
        let all = self.all.iter().enumerate();
        let splines = all.filter(|(_, own)| own.element.is_spline());
        let block = |(i, _)| Ruled {
            rule: Rule::Block(i),
            origin: Origin::Generated,
        };
        self.rules.extend(splines.map(block));
    }

    /// Lets the elements around an outline meet at their ends
    fn join(&mut self, range: Range<usize>) {
        if let Element::Circle { .. } = self.all[range.start].element {
            return;
        }
        let next = range.clone().cycle().skip(1);
        for (i, j) in range.clone().zip(next) {
            let (a, b) = (&self.all[i], &self.all[j]);
            // both keep their place, and so does where they meet
            if a.element.is_spline() && b.element.is_spline() {
                continue;
            }
            let (first, second) = ((i, a.ends()[1]), (j, b.ends()[0]));
            let (out, on) = (a.heading(first.1), b.heading(second.1));
            let has_arc = [a, b]
                .iter()
                .any(|own| matches!(own.element, Element::Arc { .. }));
            let has_spline = a.element.is_spline() || b.element.is_spline();
            let is_smooth = has_arc && !has_spline && out.cross(on).abs() <= SMOOTH;
            let is_tangent = is_smooth && out.dot(on) > 0.0 && {
                let runs_alike = a.is_backward == b.is_backward;
                self.guess(Rule::Tangent {
                    first,
                    second,
                    angle: if runs_alike { -FRAC_PI_2 } else { FRAC_PI_2 },
                })
            };
            if !is_tangent {
                self.say(Rule::Coincident(
                    Subject::On(first.0, first.1),
                    Subject::On(second.0, second.1),
                ));
            }
        }
    }

    fn level(&mut self) {
        for (i, own) in self.all.iter().enumerate() {
            let Element::Line { from, to } = own.element else {
                continue;
            };
            if (to.y - from.y).abs() <= SAME {
                self.guess(Rule::Horizontal(i));
            } else if (to.x - from.x).abs() <= SAME {
                self.guess(Rule::Vertical(i));
            }
        }
    }

    /// Circles around the origin or each other, on an axis, or on both sides of the origin or an axis
    fn middles(&mut self) {
        let circles = self.round(false);
        for &(i, center) in &circles {
            let own = Subject::On(i, Spot::Middle);
            if center.len() <= MEANT {
                self.guess(Rule::Coincident(own, Subject::Origin));
                continue;
            }
            let same = |&&(j, other): &&(usize, V2)| j < i && other.distance_to(center) <= MEANT;
            if let Some(&(j, _)) = circles.iter().find(same) {
                self.guess(Rule::Coincident(own, Subject::On(j, Spot::Middle)));
            }
        }
        for (k, &(i, a)) in circles.iter().enumerate() {
            let pair = |j: usize| [(i, Spot::Middle), (j, Spot::Middle)];
            for &(j, b) in &circles[k + 1..] {
                if a.len() <= MEANT || self.radius_of(i) != self.radius_of(j) {
                    continue;
                }
                if (a + b).len() <= MEANT {
                    self.guess(Rule::AroundOrigin(pair(j)));
                } else if (a.x + b.x).abs() <= MEANT && (a.y - b.y).abs() <= MEANT {
                    self.guess(Rule::AcrossAxis(pair(j), SketchAxis::Y));
                } else if (a.y + b.y).abs() <= MEANT && (a.x - b.x).abs() <= MEANT {
                    self.guess(Rule::AcrossAxis(pair(j), SketchAxis::X));
                }
            }
        }
        for &(i, center) in &circles {
            self.on_axes((i, Spot::Middle), center);
        }
    }

    fn on_axes(&mut self, own: (usize, Spot), at: V2) {
        if at.y.abs() <= MEANT {
            self.guess(Rule::OnAxis(own, SketchAxis::X));
        }
        if at.x.abs() <= MEANT {
            self.guess(Rule::OnAxis(own, SketchAxis::Y));
        }
    }

    fn radius_of(&self, i: usize) -> Option<u64> {
        match self.all[i].element {
            Element::Circle { radius, .. } | Element::Arc { radius, .. } => {
                // two that differ by rounding are the same
                Some((radius / MEANT).round() as u64)
            }
            Element::Line { .. } | Element::Spline(_) => None,
        }
    }

    /// Keeps the outline around the origin, if it is there
    fn halves(&mut self, outline: Range<usize>) {
        let corners: Vec<(usize, Spot)> = outline.map(|i| (i, self.all[i].ends()[0])).collect();
        for (k, &a) in corners.iter().enumerate() {
            for &b in &corners[k + 1..] {
                if (self.at(a) + self.at(b)).len() <= MEANT && self.at(a).len() > MEANT {
                    self.guess(Rule::AroundOrigin([a, b]));
                }
            }
        }
    }

    /// One size for all round corners of an outline that are alike, and one for all holes
    ///
    /// Whoever drew them gave each a size of its own. That the sizes belong together is a guess
    fn radii(&mut self, loops: &[Range<usize>]) {
        let circles = self.round(false).into_iter().map(|own| own.0).collect();
        let arcs = loops.iter().map(|range| {
            let is_arc = |i: &usize| matches!(self.all[*i].element, Element::Arc { .. });
            range.clone().filter(is_arc).collect::<Vec<_>>()
        });
        let groups: Vec<Vec<usize>> = arcs.chain([circles]).collect();
        for group in groups {
            for (k, &i) in group.iter().enumerate() {
                let same = |&&j: &&usize| self.radius_of(j) == self.radius_of(i);
                if let Some(&j) = group[..k].iter().find(same) {
                    self.guess(Rule::Equal(j, i));
                }
            }
            for i in group {
                match self.all[i].element {
                    Element::Circle { radius, .. } => self.say(Rule::Diameter(i, 2.0 * radius)),
                    Element::Arc { radius, .. } => self.say(Rule::Radius(i, radius)),
                    Element::Line { .. } | Element::Spline(_) => false,
                };
            }
        }
    }

    /// The width and the height of the outline, between its outermost straight sides
    fn extent(&mut self, outline: Range<usize>) {
        let mut upright = Vec::new();
        let mut level = Vec::new();
        for i in outline {
            if let Element::Line { from, to } = self.all[i].element {
                if (to.x - from.x).abs() <= SAME {
                    upright.push((from.x, i));
                } else if (to.y - from.y).abs() <= SAME {
                    level.push((from.y, i));
                }
            }
        }
        let ends = |all: &[(f64, usize)]| {
            let low = all.iter().min_by(|a, b| a.0.total_cmp(&b.0)).copied();
            let high = all.iter().max_by(|a, b| a.0.total_cmp(&b.0)).copied();
            low.zip(high).map(|(a, b)| [a.1, b.1])
        };
        let start = |i| Subject::On(i, Spot::Start);
        if let Some([a, b]) = ends(&upright) {
            self.size_x(start(a), start(b));
        }
        if let Some([a, b]) = ends(&level) {
            self.size_y(start(a), start(b));
        }
    }

    fn place_of(&self, subject: Subject) -> V2 {
        match subject {
            Subject::Origin => V2 { x: 0.0, y: 0.0 },
            Subject::On(i, spot) => self.at((i, spot)),
        }
    }

    /// The distance along x, from the lower place to the higher one
    fn size_x(&mut self, a: Subject, b: Subject) {
        let by = self.place_of(b).x - self.place_of(a).x;
        if by > MEANT {
            self.choose(Rule::DistanceX(a, b, by));
        } else if by < -MEANT {
            self.choose(Rule::DistanceX(b, a, -by));
        }
    }

    fn size_y(&mut self, a: Subject, b: Subject) {
        let by = self.place_of(b).y - self.place_of(a).y;
        if by > MEANT {
            self.choose(Rule::DistanceY(a, b, by));
        } else if by < -MEANT {
            self.choose(Rule::DistanceY(b, a, -by));
        }
    }

    /// The lengths of all sides, and the way of those that are neither level nor upright
    fn sides(&mut self) {
        for (i, own) in self.all.iter().enumerate() {
            let Element::Line { from, to } = own.element else {
                continue;
            };
            let ends = [Subject::On(i, Spot::Start), Subject::On(i, Spot::End)];
            if (to.y - from.y).abs() <= SAME {
                self.size_x(ends[0], ends[1]);
            } else if (to.x - from.x).abs() <= SAME {
                self.size_y(ends[0], ends[1]);
            } else {
                let way = own.element.heading(Spot::Start);
                self.choose(Rule::Angle(i, atan2(way.y, way.x)));
                self.choose(Rule::Length(i, from.distance_to(to)));
            }
        }
    }

    /// Where each corner and each center is, as far as it can still move
    fn places(&mut self) {
        let ends = self.all.iter().enumerate().flat_map(|(i, own)| {
            let is_open = !matches!(own.element, Element::Circle { .. } | Element::Spline(_));
            is_open.then(|| (i, own.ends()[0]))
        });
        let centers = self.round(true).into_iter();
        let all: Vec<(usize, Spot)> = ends
            .chain(centers.map(|(i, _)| (i, Spot::Middle)))
            .collect();
        for own in all {
            if self.is_done() {
                return;
            }
            self.on_axes(own, self.at(own));
            let subject = Subject::On(own.0, own.1);
            self.size_x(Subject::Origin, subject);
            self.size_y(Subject::Origin, subject);
        }
    }
}
