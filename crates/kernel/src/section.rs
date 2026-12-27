//! The flat outline of a solid on a plane

use std::collections::HashSet;

use crate::affine::Affine;
use crate::budget::check_budget;
use crate::curve::{Curve, MEET};
use crate::drawing::{Drawing, FillRule};
use crate::error::ShapeError;
use crate::faces::FaceNumber;
use crate::ids::{PointId, Side, Table, Triangle};
use crate::path::Loop;
use crate::path::tidy::tidy_curves;
use crate::plane::Plane;
use crate::profile::Profile;
use crate::region::polygon_area;
use crate::sheet::Sheet;
use crate::solid::Solid;
use crate::sweep::extrude;
use crate::tolerance::{LEVEL, Tolerance};
use crate::vector::{V2, V3, v2};

mod crest;
mod halves;
mod restored;
mod seen;

pub use halves::Halves;
pub use restored::ExactSheet;

pub(crate) use halves::unless_empty;

/// A corner closer to a plane than this counts as on it, in mm
const CLEAR_OF_PLANE: f64 = 1e-4;

/// Faces of a cut lie this close to the plane that made it, in mm
const ON_CUT: f64 = 1e-5;

/// A corner of a cut, with the wall that the side from it to the next corner runs along
#[derive(Clone, Copy, Debug)]
struct Mark {
    at: V2,
    wall: FaceNumber,
}

/// The corners of one outline of a cut
type Ring = Vec<Mark>;

/// What a plane cuts out of a solid, before it is a drawing
struct CutOut {
    /// The solid that the walls belong to, if it is another one than the one that was cut
    half: Option<Solid>,
    rings: Vec<Ring>,
    /// Against this direction, the material is on the left of each outline
    facing: V3,
}

impl Solid {
    /// The flat outline on a plane, as a drawing on that plane with one profile per separate area
    ///
    /// Where the plane runs along a face, the section is the one just in front of it. Gives none
    /// when the plane passes beside the solid or only touches it
    pub fn section(&self, on: Plane) -> Result<Option<Sheet>, ShapeError> {
        check_budget()?;
        let drawing = match self.plain_section(on) {
            Some(drawing) => Some(drawing),
            None => self.cut_section(on)?,
        };
        Ok(drawing.map(|d| d.on(on)))
    }

    /// The section of any solid, by a cut
    fn cut_section(&self, on: Plane) -> Result<Option<Drawing>, ShapeError> {
        let Some(cut) = self.cut_out(on)? else {
            return Ok(None);
        };
        cut.drawing().map(Some)
    }

    /// The outlines of any solid on a plane, by a cut
    fn cut_out(&self, on: Plane) -> Result<Option<CutOut>, ShapeError> {
        let height = |p: V3| (p - on.origin()).dot(on.normal().vector());
        // a plane under the solid would show its underside
        if !self.points().iter().any(|&p| height(p) < -LEVEL) {
            return Ok(None);
        }
        let Some(half) = unless_empty(self.intersect(&self.half_space(on)?))? else {
            return Ok(None);
        };
        let down = on.normal().vector() * -1.0;
        let lies: Table<Triangle, bool> = half
            .triangles()
            .map(|t| {
                half.normal(t).unit().dot(down) > 0.9
                    && half
                        .triangle(t)
                        .iter()
                        .all(|&p| (p - on.origin()).dot(down).abs() <= ON_CUT)
            })
            .collect();
        if !lies.iter().any(|&l| l) {
            return Ok(None);
        }
        // seen against the normal of the cut face the outlines run the other way round, and mirror
        // back
        let rings = half.rim_sides(&lies, half.corners().ids());
        let rings = rings.iter().map(|ring| {
            let marks = ring.iter().map(|&h| Mark {
                at: on.to_local(half.corner(h)),
                wall: half.face_numbers()[half.pair()[h].triangle()],
            });
            marks.collect()
        });
        Ok(Some(CutOut {
            rings: rings.collect(),
            facing: down,
            half: Some(half),
        }))
    }

    /// The section where the plane is clear of every corner and the outlines are clear of each
    /// other, or none
    ///
    /// It only follows the triangles that cross the plane, so it is much faster than cutting the
    /// solid. Everything else needs that cut: faces in the plane, and shells that touch or overlap
    fn plain_section(&self, on: Plane) -> Option<Drawing> {
        self.plain_cut_out(on).map(|(_, drawing)| drawing)
    }

    /// The same with the walls that each side runs along
    fn plain_cut_out(&self, on: Plane) -> Option<(CutOut, Drawing)> {
        let normal = on.normal().vector();
        let height: Table<PointId, f64> = self.points().map(|&p| (p - on.origin()).dot(normal));
        if height.iter().any(|h| h.abs() < CLEAR_OF_PLANE) {
            return None;
        }
        let above = |h: Side| height[self.corners()[h]] > 0.0;
        let mut seen: Table<Side, bool> = Table::filled(self.corners().len(), false);
        let mut loops = Vec::new();
        let mut rings: Vec<Ring> = Vec::new();
        let (mut area, mut around) = (0.0, 0.0);
        for start in self.corners().ids() {
            if seen[start] || !above(start) || above(start.after()) {
                continue;
            }
            let mut ring: Ring = Vec::new();
            // from the side that goes down through the plane to the one that goes up, with the
            // material on the left
            let mut h = start;
            loop {
                seen[h] = true;
                let (i, k) = (self.corners()[h], self.corners()[h.after()]);
                let (a, b) = (self.points()[i], self.points()[k]);
                let p = on.to_local(a + (b - a) * (height[i] / (height[i] - height[k])));
                let wall = self.face_numbers()[h.triangle()];
                match ring.last_mut() {
                    // the side between two corners in one place is gone
                    Some(last) if (p - last.at).len() <= MEET => last.wall = wall,
                    _ => ring.push(Mark { at: p, wall }),
                }
                let up = if above(h.before()) {
                    h.after()
                } else {
                    h.before()
                };
                h = self.pair()[up];
                if h == start {
                    break;
                }
            }
            while ring.len() > 1 && (ring[0].at - ring[ring.len() - 1].at).len() <= MEET {
                ring.pop();
            }
            let points: Vec<V2> = ring.iter().map(|m| m.at).collect();
            loops.push(tidy_loop(&points)?);
            area += polygon_area(&points);
            for (i, &p) in points.iter().enumerate() {
                around += (points[(i + 1) % points.len()] - p).len();
            }
            rings.push(ring);
        }
        if loops.is_empty() {
            return None;
        }
        let drawing = Drawing::from_loops(&loops, FillRule::EvenOdd).ok()?;
        // a shell inside of the material of another one is no hole
        let is_same = (drawing.area() - area).abs() <= 2.0 * MEET * around;
        let cut = CutOut {
            half: None,
            rings,
            facing: normal,
        };
        is_same.then_some((cut, drawing))
    }

    /// A block on the front of a plane that is larger than the solid on all other sides
    pub(crate) fn half_space(&self, by: Plane) -> Result<Self, ShapeError> {
        let b = self.bounds();
        let size = b.size().len() + 1.0;
        // centered below the solid, so that a plane far away from it works as well
        let middle = by.to_local(b.center());
        let height = (b.center() - by.origin()).dot(by.normal().vector()).abs() + size;
        let low = v2(middle.x - size, middle.y - size);
        let wide = 2.0 * size;
        let flat = Loop::polygon(&[
            low,
            v2(low.x + wide, low.y),
            v2(low.x + wide, low.y + wide),
            v2(low.x, low.y + wide),
        ])?;
        extrude(&Profile::new(flat)?, height, Tolerance::STANDARD)?.moved(Affine::onto(by))
    }

    /// The loops around the marked triangles, each with the marked side on its left seen from
    /// outside. `among` has at least the sides of all marked triangles
    pub(crate) fn rims(
        &self,
        marked: &Table<Triangle, bool>,
        among: impl IntoIterator<Item = Side>,
    ) -> Vec<Vec<V3>> {
        let rings = self.rim_sides(marked, among);
        let corners = |ring: Vec<Side>| ring.into_iter().map(|h| self.corner(h)).collect();
        rings.into_iter().map(corners).collect()
    }

    /// The same loops as the sides of the marked triangles that they run along
    fn rim_sides(
        &self,
        marked: &Table<Triangle, bool>,
        among: impl IntoIterator<Item = Side>,
    ) -> Vec<Vec<Side>> {
        let mut seen: HashSet<Side> = HashSet::new();
        let is_beside = |h: Side| marked[self.pair()[h].triangle()];
        let mut out = Vec::new();
        for start in among {
            if seen.contains(&start) || !marked[start.triangle()] || is_beside(start) {
                continue;
            }
            let mut ring = Vec::new();
            let mut h = start;
            loop {
                seen.insert(h);
                ring.push(h);
                // turn around the next corner through marked triangles until the next rim
                h = h.after();
                while is_beside(h) {
                    h = self.pair()[h].after();
                }
                if h == start {
                    break;
                }
            }
            out.push(ring);
        }
        out
    }
}

impl CutOut {
    fn drawing(&self) -> Result<Drawing, ShapeError> {
        let points = |ring: &Ring| ring.iter().map(|m| m.at).collect::<Vec<V2>>();
        let rings = self.rings.iter().map(points);
        let loops: Vec<Loop> = rings.filter_map(|points| tidy_loop(&points)).collect();
        Drawing::from_loops(&loops, FillRule::EvenOdd)
    }
}

/// The straight sides between points as a loop, or none if fewer than three are left
fn tidy_loop(points: &[V2]) -> Option<Loop> {
    let sides = points.iter().enumerate().map(|(i, &from)| Curve::Line {
        from,
        to: points[(i + 1) % points.len()],
    });
    let curves = tidy_curves(sides.collect());
    (curves.len() >= 3).then(|| Loop::of_curves(curves))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod restored_tests;
