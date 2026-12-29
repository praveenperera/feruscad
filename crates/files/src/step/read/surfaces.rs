//! The surfaces of faces

use std::f64::consts::{PI, TAU};

use feruscad_kernel::ShapeErrorKind::Mismatch;
use feruscad_kernel::trig::{atan2, hypot, sin_cos_degrees};
use feruscad_kernel::{
    Axis, Direction, EdgeCurve, EdgeUse, REACH, Surface, SurfaceSpline, SweptSpline, Tolerance,
    TrimmedFace, TrimmedSurface, V3, v3,
};

use super::book::{Id, Record};
use super::drawing::{Drawing, Unread};
use super::frame::Frame;
use crate::error::{
    ImportError,
    ImportErrorKind::{BadNumber, BadSyntax, Shape},
};

/// Below this many degrees a cone is no cone
const LEAST_DEGREES: f64 = 1e-9;

/// How a curve leaves a surface behind
#[derive(Clone, Copy)]
enum Sweep {
    Turned,
    Extruded,
}

/// Closer than this to its axis, in mm, a ring that goes through the axis may have its point there
const NEAR_AXIS: f64 = 1e-3;

/// The outlines that a face names, before anybody knows its surface
#[derive(Clone, Copy)]
pub(super) struct Bounds<'a> {
    pub(super) ids: &'a [Id],
    /// They run clockwise around the face, seen from the tip of the normal of its surface
    pub(super) is_mirrored: bool,
}

/// A ring whose tube is wider than the circle that it runs on, so that it goes through its own axis
struct CrossingRing {
    frame: Frame,
    ring: f64,
    tube: f64,
}

/// A face that has no outlines yet
fn bare(surface: TrimmedSurface) -> TrimmedFace {
    TrimmedFace {
        surface,
        outlines: Vec::new(),
        is_open_side: false,
    }
}

impl Drawing<'_> {
    /// A surface with the material behind it if `outward`, or in front of it, as a face that has no
    /// outlines yet
    ///
    /// The `bounds` of the face are only needed for a surface without ends
    pub(super) fn surface(
        &mut self,
        id: Id,
        outward: bool,
        bounds: Bounds<'_>,
    ) -> Result<TrimmedFace, Unread> {
        let words = self.book.records(id)?;
        if let [r] = &words[..] {
            match r.word() {
                "SURFACE_OF_REVOLUTION" => {
                    return self.swept(r, Sweep::Turned, outward, bounds.ids);
                }
                "SURFACE_OF_LINEAR_EXTRUSION" => {
                    return self.swept(r, Sweep::Extruded, outward, bounds.ids);
                }
                "DEGENERATE_TOROIDAL_SURFACE" => return self.crossing_ring(r, outward, bounds),
                "PLANE"
                | "CYLINDRICAL_SURFACE"
                | "CONICAL_SURFACE"
                | "SPHERICAL_SURFACE"
                | "TOROIDAL_SURFACE" => {
                    let surface = self.plain(r, outward)?;
                    return Ok(bare(TrimmedSurface::Plain(surface)));
                }
                _ => {}
            }
        }
        Ok(bare(self.spline_surface(&words)?.simplest(outward)))
    }

    fn plain(&self, r: &Record<'_>, outward: bool) -> Result<Surface, ImportError> {
        let f = self.frame_of(r)?;
        let z = Direction::new(f.z).map_err(|e| r.fault(Shape(e)))?;
        let axis = Axis {
            through: f.at,
            direction: z,
        };
        let hollow = !outward;
        Ok(match r.word() {
            "PLANE" => Surface::Flat {
                through: f.at,
                outward: if outward { z } else { z.reversed() },
            },
            "CYLINDRICAL_SURFACE" => Surface::Cylinder {
                axis,
                radius: self.size(r, 2)?,
                hollow,
            },
            "SPHERICAL_SURFACE" => Surface::Sphere {
                center: f.at,
                radius: self.size(r, 2)?,
                hollow,
            },
            "TOROIDAL_SURFACE" => Surface::Torus {
                axis,
                ring_radius: self.size(r, 2)?,
                tube_radius: self.size(r, 3)?,
                hollow,
            },
            _ => {
                let radius = r.real(2)? * self.units.scale;
                let degrees = r.real(3)? * self.units.angle;
                let is_cone = degrees.abs() > LEAST_DEGREES && degrees.abs() < 90.0;
                // it may start at its tip, where a cylinder needs a size
                if !(0.0..=REACH).contains(&radius) || !is_cone {
                    return Err(r.fault(BadNumber));
                }
                let (sin, cos) = sin_cos_degrees(degrees);
                // with an angle below zero it gets narrower along its axis, so it opens the other
                // way
                let direction = if degrees > 0.0 { z } else { z.reversed() };
                Surface::Cone {
                    axis: Axis {
                        through: f.at - f.z * (radius * cos / sin),
                        direction,
                    },
                    degrees: degrees.abs(),
                    hollow,
                }
            }
        })
    }

    /// A ring that goes through its own axis, of which the file means the outside or the spindle in it
    ///
    /// Such a face is the round of a rim that is narrower than the round. It stays a ring with its
    /// sizes while it keeps clear of the axis. Around a point on the axis the ring has no smooth
    /// surface, so there the circle turns around the axis as a spline
    fn crossing_ring(
        &mut self,
        r: &Record<'_>,
        outward: bool,
        bounds: Bounds<'_>,
    ) -> Result<TrimmedFace, Unread> {
        let frame = self.frame_of(r)?;
        let own = CrossingRing {
            frame,
            ring: self.size(r, 2)?,
            tube: self.size(r, 3)?,
        };
        let is_outside = r.is_true(4)?;
        // the format has this record for no other ring
        if own.ring >= own.tube {
            return Err(r.fault(BadNumber).into());
        }
        let direction = Direction::new(frame.z).map_err(|e| r.fault(Shape(e)))?;
        let axis = Axis {
            through: frame.at,
            direction,
        };
        if is_outside && self.is_beside_axis(&own, bounds)? {
            return Ok(bare(TrimmedSurface::Plain(Surface::Torus {
                axis,
                ring_radius: own.ring,
                tube_radius: own.tube,
                hollow: !outward,
            })));
        }
        let profile = EdgeCurve::Ellipse {
            center: frame.at + frame.x * own.ring,
            x: frame.x * own.tube,
            y: frame.z * own.tube,
        };
        let up = frame.z * ((own.tube - own.ring) * (own.tube + own.ring)).sqrt();
        let points = [frame.at - up, frame.at + up];
        let ends = if is_outside {
            points
        } else {
            [points[1], points[0]]
        };
        let reach = self.reach(bounds.ids)?;
        // the controls of nine curves around the axis with nine each
        self.count(r, 81, [2, 2])?;
        let turned = SurfaceSpline::turned(&profile, axis, &reach, Some(ends))
            .map_err(|e| r.fault(Shape(e)))?;
        Ok(TrimmedFace {
            // programs do not agree on which side of a spindle its normal points to
            is_open_side: turned.is_open_side || !is_outside,
            ..bare(turned.spline.simplest(outward))
        })
    }

    /// Whether a face on the outside of a ring through its axis has none of the two points on the
    /// axis in it, as the outlines tell
    ///
    /// Rolled out flat, such a face lies to the left of outlines that go nowhere together
    fn is_beside_axis(
        &mut self,
        own: &CrossingRing,
        bounds: Bounds<'_>,
    ) -> Result<bool, ImportError> {
        let (mut turned, mut area) = (0.0, 0.0);
        for &bound in bounds.ids {
            let forward = self.book.record(bound)?.is_true(2)?;
            let mut row = self.outline(bound)?;
            if forward == bounds.is_mirrored {
                row = row.into_iter().rev().map(EdgeUse::turned).collect();
            }
            let mut last: Option<[f64; 2]> = None;
            for used in row {
                let edge = &self.body.edges[used.edge];
                // an edge that has no places is told when the body closes
                let Ok(mut places) = edge.places(&self.body.corners, Tolerance::STANDARD) else {
                    return Ok(false);
                };
                if !used.forward {
                    places.reverse();
                }
                for p in places {
                    let d = p - own.frame.at;
                    let (x, y, z) = (d.dot(own.frame.x), d.dot(own.frame.y), d.dot(own.frame.z));
                    let out = hypot(x, y);
                    if out <= NEAR_AXIS {
                        return Ok(false);
                    }
                    let (around, up) = (atan2(y, x), atan2(z, out - own.ring));
                    if let Some([before, low]) = last {
                        let mut by = around - before;
                        by -= TAU * (by / TAU).round();
                        turned += by;
                        area -= by * (low + up) / 2.0;
                    }
                    last = Some([around, up]);
                }
            }
        }
        Ok(turned.abs() < PI && area > 0.0)
    }

    /// A surface that a curve leaves behind
    fn swept(
        &mut self,
        r: &Record<'_>,
        sweep: Sweep,
        outward: bool,
        bounds: &[Id],
    ) -> Result<TrimmedFace, Unread> {
        // how much of it the face takes
        let reach = self.reach(bounds)?;
        let how = match sweep {
            Sweep::Turned => "turned",
            Sweep::Extruded => "extruded",
        };
        let strange = |kind: &str| Unread::Strange(format!("{how} {kind}").into());
        let refused = |e| Unread::Damaged(r.fault(Shape(e)));
        let before = self.work;
        let curve = r.id(1)?;
        let profile = match self.curve(curve) {
            Err(Unread::Strange(kind)) => return Err(strange(&kind)),
            other => other?,
        };
        match profile {
            EdgeCurve::Line => return Err(strange("line")),
            EdgeCurve::Hyperbola { .. } => return Err(strange("hyperbola")),
            EdgeCurve::Parabola { .. } => return Err(strange("parabola")),
            EdgeCurve::Ellipse { .. } | EdgeCurve::Spline(_) => {}
        }
        // a whole turn has nine times the controls of its curve
        self.count_work(r, 5usize.saturating_mul(self.work.saturating_sub(before)))?;
        match sweep {
            Sweep::Extruded => {
                let (along, length) = self.book.vector(r.id(2)?)?;
                // the edges tell how far it goes, but nothing is pulled by zero
                if length == 0.0 {
                    return Err(self.book.fault(r.id(2)?, BadNumber).into());
                }
                let way = Direction::new(along).map_err(refused)?;
                let made = SurfaceSpline::pulled(&profile, way, &reach).map_err(refused)?;
                Ok(bare(made.simplest(outward)))
            }
            Sweep::Turned => {
                let axis = self.axis(r.id(2)?)?;
                let ends = self.cut_ends(curve, &profile)?;
                let SweptSpline {
                    spline,
                    is_open_side,
                } = SurfaceSpline::turned(&profile, axis, &reach, ends).map_err(|e| {
                    // the curve is there twice around the axis, and the file does not say which
                    // part of it counts
                    if e.kind == Mismatch {
                        strange("curve that crosses its axis")
                    } else {
                        refused(e)
                    }
                })?;
                Ok(TrimmedFace {
                    is_open_side,
                    ..bare(spline.simplest(outward))
                })
            }
        }
    }

    fn axis(&self, id: Id) -> Result<Axis, ImportError> {
        let r = self.book.record(id)?;
        if r.word() != "AXIS1_PLACEMENT" {
            return Err(r.fault(BadSyntax));
        }
        const UP: V3 = v3(0.0, 0.0, 1.0);
        let direction = Direction::new(self.book.way(&r, 2, UP)?);
        Ok(Axis {
            through: self.book.point(r.id(1)?, self.units.scale)?,
            direction: direction.map_err(|e| r.fault(Shape(e)))?,
        })
    }
}
