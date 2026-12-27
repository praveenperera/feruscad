//! Writes SVG files

use std::fmt::{Arguments, Write};

use feruscad_kernel::{Bounds2, Curve, V2, v2};

use crate::blueprint::{Area, Blueprint, LinePurpose, Purpose, Shape};

/// Space around the drawing in the look of a picture, in mm. A line at the very edge of the page
/// would lose half of its width
const ROOM: f64 = 5.0;

/// Shortest side of a page, in mm. A page without a width shows nothing, not even a straight line
const LEAST_PAGE: f64 = 1.0;

/// Width of a line that a machine follows, in mm. Laser cutters engrave lines above 0.025 mm
/// instead of cutting them
const HAIRLINE: f64 = 0.02;

/// Width of an outline in a picture, in mm
const DRAWN: f64 = 0.25;

/// What an SVG file is for
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SvgLook {
    /// Thin lines without a fill, in one color for each purpose, which is how laser cutters tell
    /// them apart: outlines and cuts are red, holes are blue, engraving is black, folds are green
    /// and construction lines are gray. The page is exactly as large as the drawing, and holes have
    /// a layer of their own
    #[default]
    Cut,
    /// A picture to look at, with filled areas, black edges and 5 mm of room around the drawing.
    /// Holes belong to the area that they are in
    Picture,
}

impl SvgLook {
    fn margin(self) -> f64 {
        match self {
            Self::Cut => 0.0,
            Self::Picture => ROOM,
        }
    }

    /// Upper left corner of the exported page in the coordinates of the drawing
    pub fn page_origin(self, bounds: Bounds2) -> V2 {
        v2(
            number(bounds.low().x - self.margin()),
            number(bounds.high().y + self.margin()),
        )
    }
}

/// Writes a drawing as an SVG file in real millimeters
///
/// Circles, ellipses, arcs and Beziers stay exact, and every layer is a group with its name as the
/// `id`. The coordinates are those of the drawing with y turned, as SVG counts downward, rounded to
/// six decimals. The same drawing always gives the same text
pub fn write_svg(print: &Blueprint, look: SvgLook) -> String {
    let room = look.margin();
    let page = print.bounds();
    let origin = look.page_origin(page);
    let [left, top] = [origin.x, -origin.y + 0.0];
    let [width, height] =
        [page.width(), page.height()].map(|size| number((size + 2.0 * room).max(LEAST_PAGE)));
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    put(
        &mut out,
        format_args!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}mm\" height=\"{height}mm\" \
             viewBox=\"{left} {top} {width} {height}\">\n<title>{}</title>\n",
            escaped(&print.title().to_string())
        ),
    );
    match look {
        SvgLook::Cut => cut(&mut out, print),
        SvgLook::Picture => picture(&mut out, print),
    }
    out.push_str("</svg>\n");
    out
}

fn put(out: &mut String, text: Arguments<'_>) {
    out.write_fmt(text).expect("a string takes everything");
}

fn cut(out: &mut String, print: &Blueprint) {
    for part in print.strokes() {
        let color = match part.purpose {
            Purpose::Outline | Purpose::Lines(LinePurpose::Cut) => "#ff0000",
            Purpose::Hole => "#0000ff",
            Purpose::Lines(LinePurpose::Engrave) => "#000000",
            Purpose::Lines(LinePurpose::Fold) => "#00ff00",
            Purpose::Lines(LinePurpose::Construction) => "#808080",
        };
        put(
            out,
            format_args!(
                "<g id=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{HAIRLINE}\">\n",
                part.name
            ),
        );
        for shape in part.shapes {
            if part.purpose == Purpose::Outline && matches!(shape, Shape::Open(_)) {
                out.push_str("<g stroke=\"#000000\">\n");
                draw(out, shape);
                out.push_str("</g>\n");
            } else {
                draw(out, shape);
            }
        }
        out.push_str("</g>\n");
    }
}

fn picture(out: &mut String, print: &Blueprint) {
    // an enclosing fill must not cover a smaller feature on an earlier layer
    let mut fills: Vec<_> = print
        .layers()
        .iter()
        .filter_map(|layer| {
            let (areas, marks) = layer.material()?;
            let size = areas
                .iter()
                .map(|area| {
                    let bounds = area.outline.bounds();
                    bounds.width() * bounds.height()
                })
                .fold(0.0, f64::max);
            Some((size, layer.name(), areas, marks))
        })
        .collect();
    fills.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, name, areas, marks) in fills {
        put(
            out,
            format_args!(
                "<g id=\"{}\" fill=\"#d9e2ec\" fill-rule=\"evenodd\" stroke=\"#000000\" \
                     stroke-width=\"{DRAWN}\">\n",
                name
            ),
        );
        for area in areas {
            fill(out, area);
        }
        if !marks.is_empty() {
            out.push_str("<g fill=\"none\" stroke-width=\"0.13\">\n");
            for shape in marks {
                draw(out, shape);
            }
            out.push_str("</g>\n");
        }
        out.push_str("</g>\n");
    }
    // lines stay visible on top of the areas
    for part in print.strokes() {
        let Purpose::Lines(purpose) = part.purpose else {
            continue;
        };
        let look = match purpose {
            LinePurpose::Cut => "stroke=\"#000000\" stroke-width=\"0.25\"",
            LinePurpose::Engrave => "stroke=\"#000000\" stroke-width=\"0.13\"",
            LinePurpose::Fold => {
                "stroke=\"#000000\" stroke-width=\"0.13\" stroke-dasharray=\"3 1\""
            }
            LinePurpose::Construction => {
                "stroke=\"#808080\" stroke-width=\"0.13\" stroke-dasharray=\"1 1\""
            }
        };
        put(
            out,
            format_args!("<g id=\"{}\" fill=\"none\" {look}>\n", part.name),
        );
        for shape in part.shapes {
            draw(out, shape);
        }
        out.push_str("</g>\n");
    }
}

/// An area is one element, so that its holes stay open
fn fill(out: &mut String, area: &Area) {
    if area.holes.is_empty() {
        return draw(out, &area.outline);
    }
    let loops: Vec<String> = [&area.outline]
        .into_iter()
        .chain(&area.holes)
        .map(way)
        .collect();
    put(out, format_args!("<path d=\"{}\"/>\n", loops.join(" ")));
}

fn draw(out: &mut String, shape: &Shape) {
    match shape {
        Shape::Circle { center, radius } => {
            let [x, y, r] = [center.x, -center.y, *radius].map(number);
            put(
                out,
                format_args!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\"/>\n"),
            );
        }
        Shape::Open(path) if let [Curve::Line { from, to }] = *path.curves() => {
            let [x1, y1, x2, y2] = [from.x, -from.y, to.x, -to.y].map(number);
            put(
                out,
                format_args!("<line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\"/>\n"),
            );
        }
        _ => put(out, format_args!("<path d=\"{}\"/>\n", way(shape))),
    }
}

/// The shape as the `d` attribute of a path
fn way(shape: &Shape) -> String {
    match shape {
        Shape::Circle { center, radius } => {
            let r = number(*radius);
            // quarters, since rounded ends that are half a turn apart would put the center off
            let ends =
                [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0)].map(|(x, y)| {
                    let p = *center + v2(x, y) * *radius;
                    format!("{} {}", number(p.x), number(-p.y))
                });
            format!("M {} Z", ends.join(&format!(" A {r} {r} 0 0 0 ")))
        }
        Shape::Ellipse { outline: l, .. } | Shape::Closed(l) => l.svg_path(),
        Shape::Open(p) => p.svg_path(),
    }
}

/// Rounds to six decimals, as the paths of the kernel are. Adding zero turns -0 into 0
fn number(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

/// A title between two tags. It has no control characters, and the two other signs that XML does not
/// allow become a replacement mark
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}
