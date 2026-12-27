//! Points, curves and axes that a designer drew beside the bodies
//!
//! None of them was ever a solid, so a file is whole without them. Whatever is not surely one of
//! these stays a body that cannot be read, since it may be what is left of a solid

use super::book::{Book, Id};
use super::model::ReferenceKind;

const POINTS: [&str; 5] = [
    "CARTESIAN_POINT",
    "POINT_ON_CURVE",
    "POINT_ON_SURFACE",
    "POINT_REPLICA",
    "VERTEX_POINT",
];

const CURVES: [&str; 18] = [
    "LINE",
    "CIRCLE",
    "ELLIPSE",
    "HYPERBOLA",
    "PARABOLA",
    "POLYLINE",
    "TRIMMED_CURVE",
    "COMPOSITE_CURVE",
    "COMPOSITE_CURVE_ON_SURFACE",
    "BEZIER_CURVE",
    "B_SPLINE_CURVE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "QUASI_UNIFORM_CURVE",
    "UNIFORM_CURVE",
    "SURFACE_CURVE",
    "INTERSECTION_CURVE",
    "OFFSET_CURVE_3D",
    "EDGE_CURVE",
];

const AXES: [&str; 2] = ["AXIS1_PLACEMENT", "AXIS2_PLACEMENT_3D"];

/// Points, curves or axes in one record
#[derive(Clone, Copy, Debug)]
pub(super) struct Loose {
    pub(super) id: Id,
    pub(super) kind: ReferenceKind,
    pub(super) count: usize,
}

impl Book<'_> {
    /// The points, curves or axes that an item of a list of shapes is or holds. None for anything
    /// that may stand for a body
    pub(super) fn loose(&self, id: Id) -> Option<Loose> {
        let elements = match self.word(id) {
            // the format allows only points and curves in the first one, and surfaces in the second
            "GEOMETRIC_CURVE_SET" | "GEOMETRIC_SET" => self.record(id).ok()?.ids(1).ok()?,
            _ => vec![id],
        };
        let mut kinds = elements.iter().map(|&own| self.reference_kind(own));
        let first = kinds.next()??;
        let kind = kinds.try_fold(first, |all, own| {
            let own = own?;
            Some(if own == all {
                all
            } else {
                ReferenceKind::Mixed
            })
        })?;
        Some(Loose {
            id,
            kind,
            count: elements.len(),
        })
    }

    fn reference_kind(&self, id: Id) -> Option<ReferenceKind> {
        let kind_of = |word: &str| {
            [
                (&POINTS[..], ReferenceKind::Points),
                (&CURVES, ReferenceKind::Curves),
                (&AXES, ReferenceKind::Axes),
            ]
            .into_iter()
            .find_map(|(words, kind)| words.contains(&word).then_some(kind))
        };
        match self.word(id) {
            // a curve with weights has several words
            "" => {
                let words = self.records(id).ok()?;
                words.iter().find_map(|r| kind_of(r.word()))
            }
            word => kind_of(word),
        }
    }
}
