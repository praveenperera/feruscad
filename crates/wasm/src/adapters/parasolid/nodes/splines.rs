//! Auxiliary records follow the fins so they need no entity numbers

use std::borrow::Cow;

use super::{Kind, Records, Run, whole};
use crate::adapters::parasolid::Spline;

// no claim of a special knot spacing or analytic form
const UNCLASSIFIED: u8 = 1;

impl Run {
    pub(super) fn curve(self, out: &mut Records, s: &Spline<1>) {
        let [u] = &s.axes;
        let is_periodic = s.is_periodic();
        let knots = if is_periodic {
            Cow::Owned(u.around())
        } else {
            Cow::Borrowed(&u.knots)
        };
        out.pointer(self.head()).none(1);
        out.start(Kind::NurbsCurve, self.head())
            .short(u.degree)
            .int(u.count)
            .short(s.dimension())
            .int(whole(knots.len()))
            .byte(UNCLASSIFIED)
            .logical(is_periodic)
            .logical(s.is_closed(0))
            .logical(s.weights.is_some())
            .byte(UNCLASSIFIED);
        self.net(out, s, [&knots]);
    }

    /// Closed surfaces are split into nonperiodic patches before encoding
    pub(super) fn surface(self, out: &mut Records, s: &Spline<2>) {
        let [u, v] = &s.axes;
        out.pointer(self.head()).none(1);
        out.start(Kind::NurbsSurface, self.head())
            .logical(false)
            .logical(false)
            .short(u.degree)
            .short(v.degree)
            .int(u.count)
            .int(v.count)
            .byte(UNCLASSIFIED)
            .byte(UNCLASSIFIED)
            .int(whole(u.knots.len()))
            .int(whole(v.knots.len()))
            .logical(s.weights.is_some())
            .logical(s.is_closed(0))
            .logical(s.is_closed(1))
            .byte(UNCLASSIFIED)
            .short(s.dimension());
        self.net(out, s, [&u.knots, &v.knots]);
    }

    fn net<const D: usize>(self, out: &mut Records, s: &Spline<D>, knots: [&[(f64, u16)]; D]) {
        // one control array, all multiplicity arrays, then all distinct knot arrays
        for i in 1..self.count {
            out.pointer(self.at(i));
        }
        let size = whole(s.controls.len()) * u32::from(s.dimension());
        out.start_open(Kind::Controls, size, self.at(1));
        for (i, &p) in s.controls.iter().enumerate() {
            if let Some(weights) = &s.weights {
                let w = weights[i];
                out.vector(p.map(|c| c * w)).real(w);
            } else {
                out.vector(p);
            }
        }
        for (i, knots) in knots.into_iter().enumerate() {
            let count = whole(knots.len());
            out.start_open(Kind::Multiplicities, count, self.at(2 + i));
            for &(_, n) in knots {
                out.short(n);
            }
            out.start_open(Kind::Knots, count, self.at(2 + D + i));
            for &(t, _) in knots {
                out.real(t);
            }
        }
    }
}

impl<const D: usize> Spline<D> {
    fn dimension(&self) -> u16 {
        if self.weights.is_some() { 4 } else { 3 }
    }
}
