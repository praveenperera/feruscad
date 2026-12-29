//! Additional planar constructors for the language.
use super::{Registry, counted, placed};
use feruscad::{Angle, Drawing, Fault, FaultCode, Length, Loop, Path, Point2, Result};
use feruscad_kernel::{Chain, CornerJoin, FillRule, V2};

pub(super) fn register(all: &mut Registry) {
    all.function(
        "line_to",
        "a straight line to a point",
        ["path", "to"],
        |path: Path, to: Point2| path.line(to),
    );
    all.function(
        "arc_to",
        "a circular arc through a point",
        ["path", "!through", "!to"],
        |path: Path, through: Point2, to: Point2| path.arc(through, to),
    );
    all.function(
        "slot",
        "a slot between the centers of its semicircular ends",
        ["!from", "!to", "!width"],
        slot,
    );
    all.function(
        "regular_polygon",
        "a polygon with equal sides, starting on +y before rotation",
        ["!sides", "!radius", "rotation", "center"],
        regular_polygon,
    );
    all.case::<CornerJoin, _, _>("Round", "an arc around the corner", [], || {
        CornerJoin::Round
    });
    all.case::<CornerJoin, _, _>(
        "Miter",
        "extend edges to their intersection, up to four offsets",
        [],
        || CornerJoin::Miter,
    );
    all.case::<CornerJoin, _, _>("Bevel", "a straight cut across the corner", [], || {
        CornerJoin::Bevel
    });
}

fn slot(from: Point2, to: Point2, width: Length) -> Result<Loop> {
    let (a, b) = (V2::from(from), V2::from(to));
    let axis = b - a;
    if axis.len() == 0. || width.in_mm() <= 0. {
        return Err(Fault::new(
            FaultCode::BadOptions,
            "slot",
            "use distinct ends and a positive width",
        ));
    }
    let end = axis * (width.in_mm() / 2. / axis.len());
    let side = end.left();
    Path::start(a - side)?
        .line(b - side)?
        .arc(b + end, b + side)?
        .line(a + side)?
        .arc(a - end, a - side)?
        .close()
}

fn regular_polygon(
    sides: i64,
    radius: Length,
    rotation: Option<Angle>,
    center: Option<Point2>,
) -> Result<Loop> {
    let outline = feruscad_kernel::Loop::polysides(radius.in_mm(), counted("sides", sides)?, 0.)
        .map_err(|e| Fault::new(FaultCode::BadOptions, "regular polygon", e.to_string()))?;
    let points: Vec<_> = outline
        .curves()
        .iter()
        .map(|c| Point2::from(c.from_point()))
        .collect();
    let mut outline = Loop::polygon(&points)?;
    if let Some(turn) = rotation {
        outline = outline.turned(turn)?;
    }
    placed(outline, center)
}

pub(super) fn offset(
    drawing: Drawing,
    distance: Length,
    join: Option<CornerJoin>,
) -> Result<Drawing> {
    let join = join.unwrap_or_default();
    if join == CornerJoin::Round || distance.in_mm() == 0. {
        return drawing.offset(distance);
    }
    // The SDK exposes only round offsets and keeps its kernel drawing private.
    // Accept a path round trip only if every curve is exactly unchanged.
    let unsupported = || {
        Fault::new(
            FaultCode::BadOptions,
            "offset",
            "this outline cannot be transferred exactly for a non-round join",
        )
    };
    let chains =
        feruscad_files::read_svg_path(&drawing.svg_path(), 1.).map_err(|_| unsupported())?;
    let loops = chains
        .into_iter()
        .map(|c| match c {
            Chain::Closed(l) => Ok(l),
            Chain::Open(_) => Err(unsupported()),
        })
        .collect::<Result<Vec<_>>>()?;
    let base = feruscad_files::drawing_of(&loops, FillRule::NonZero).map_err(|_| unsupported())?;
    if Drawing::from(base.clone()) != drawing {
        return Err(unsupported());
    }
    base.offset(distance.in_mm(), join)
        .map(Drawing::from)
        .map_err(|e| Fault::new(FaultCode::BadOptions, "offset", e.to_string()))
}
