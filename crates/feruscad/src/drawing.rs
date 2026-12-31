//! Closed outlines, and areas with holes

use std::sync::Arc;

use crate::operation::SourceShape;
use crate::parametric::ProfileRecipe;
use crate::parametric::freeform_topo;
use crate::parametric::{
    Dim, DimPoint2, DrawingRecipe, LoopRecipe, Outline, RecordedSolid, ScopeTag, ShapeRecipe,
};
use feruscad_files::parametric::ProfileBoolOp;
use feruscad_files::{Prism, Turned};
use feruscad_kernel::{
    self as kernel, Affine2, CornerCut, CornerJoin, RectanglePosition, Tolerance, V2,
};
use feruscad_units::{Angle, Area, Length};

use crate::bounds::Bounds2;
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, FaultPlace, InStep, Result};
use crate::operation::Source;
use crate::place::{Axis, Plane};
use crate::point::Point2;
use crate::solid::Solid;
use crate::wire::{Wire, WireRecipe};

/// One closed outline that does not cross or touch itself
#[derive(Clone, Debug)]
pub struct Loop(pub(crate) Arc<kernel::Profile>, pub(crate) LoopRecipe);

impl PartialEq for Loop {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Loop {
    pub(crate) fn of_kernel(outline: kernel::Loop, step: &str) -> Result<Self> {
        kernel::Profile::new(outline)
            .step(step)
            .map(|p| Self(Arc::new(p), LoopRecipe::new(Outline::Unsupported)))
    }

    pub(crate) fn authored(mut self, outline: Outline) -> Self {
        self.1 = LoopRecipe::new(outline);
        self
    }

    /// Straight lines from corner to corner, in either direction
    pub fn polygon(corners: &[Point2]) -> Result<Self> {
        let corners: Vec<DimPoint2> = corners.iter().map(|&p| p.into()).collect();
        Self::polygon_dim(&corners)
    }

    /// The same with corners whose coordinates can be formulas of a
    /// [`ParamScope`](crate::ParamScope)
    pub fn polygon_dim(corners: &[DimPoint2]) -> Result<Self> {
        let step = "polygon";
        ScopeTag::all(corners.iter().map(DimPoint2::tag))
            .unmixed()
            .step(step)?;
        let places: Vec<V2> = corners.iter().map(|p| p.value().into()).collect();
        let outline = kernel::Loop::polygon(&places).step(step)?;
        Ok(Self::of_kernel(outline, step)?.authored(Outline::Polygon(corners.to_vec())))
    }

    /// A rectangle around the origin
    pub fn rectangle(width: Length, height: Length) -> Result<Self> {
        Self::rectangle_dim(width, height)
    }

    /// The same with sizes that can be formulas
    pub fn rectangle_dim(
        width: impl Into<Dim<Length>>,
        height: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let step = "rectangle";
        let (width, height) = (width.into(), height.into());
        width.tag().with(height.tag()).unmixed().step(step)?;
        let made = kernel::Loop::rectangle(
            width.value().in_mm(),
            height.value().in_mm(),
            RectanglePosition::default(),
        );
        Ok(Self::of_kernel(made.step(step)?, step)?.authored(Outline::Rectangle(width, height)))
    }

    /// A rectangle around the origin with round corners
    pub fn rounded_rectangle(width: Length, height: Length, radius: Length) -> Result<Self> {
        Self::rounded_rectangle_dim(width, height, radius)
    }

    /// A centered rounded rectangle whose sides and corner radius can be formulas.
    pub fn rounded_rectangle_dim(
        width: impl Into<Dim<Length>>,
        height: impl Into<Dim<Length>>,
        radius: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let step = "rounded rectangle";
        let (width, height, radius) = (width.into(), height.into(), radius.into());
        ScopeTag::all([width.tag(), height.tag(), radius.tag()])
            .unmixed()
            .step(step)?;
        // The kernel treats magnitudes below its tolerance as zero. An edited
        // radius in the shared model must still be nonnegative.
        if radius.value() < Length::ZERO {
            return Err(Fault::new(
                FaultCode::BadSize,
                step,
                "the radius must be nonnegative",
            ));
        }
        let made = kernel::Loop::rounded_rectangle(
            width.value().in_mm(),
            height.value().in_mm(),
            radius.value().in_mm(),
            RectanglePosition::default(),
        );
        Ok(Self::of_kernel(made.step(step)?, step)?
            .authored(Outline::RoundedRectangle(width, height, radius)))
    }

    /// A circle around the origin
    pub fn circle(radius: Length) -> Result<Self> {
        Self::circle_dim(radius)
    }

    /// The same with a radius that can be a formula
    pub fn circle_dim(radius: impl Into<Dim<Length>>) -> Result<Self> {
        let step = "circle";
        let radius = radius.into();
        radius.tag().unmixed().step(step)?;
        let made = kernel::Loop::circle(radius.value().in_mm()).step(step)?;
        Ok(Self::of_kernel(made, step)?.authored(Outline::Circle(radius)))
    }

    /// An ellipse around the origin with its radii along x and y
    pub fn ellipse(x: Length, y: Length) -> Result<Self> {
        Self::ellipse_dim(x, y)
    }

    /// An ellipse with formula-driven semi-axes. Use `moved_dim` to set its center.
    pub fn ellipse_dim(x: impl Into<Dim<Length>>, y: impl Into<Dim<Length>>) -> Result<Self> {
        let (x, y) = (x.into(), y.into());
        let step = "ellipse";
        x.tag().with(y.tag()).unmixed().step(step)?;
        let made = kernel::Loop::ellipse(x.value().in_mm(), y.value().in_mm()).step(step)?;
        Ok(Self::of_kernel(made, step)?.authored(ProfileRecipe::Ellipse(x, y).outline()))
    }

    /// Equal sides at equal angles around the origin, with a flat side below. `across` is the size
    /// from flat to flat, as of a nut or its wrench
    ///
    /// With an odd number of sides a corner lies above each flat, so there `across` is twice the way
    /// from the middle to a side: the size of the largest round rod that fits
    ///
    /// ```
    /// use feruscad::{Loop, mm};
    ///
    /// let nut = Loop::regular(6, mm(5.5))?;
    /// assert!((nut.bounds().height() - mm(5.5)).abs() < mm(1e-9));
    /// # Ok::<(), feruscad::Fault>(())
    /// ```
    pub fn regular(sides: usize, across: Length) -> Result<Self> {
        // Let the kernel diagnose oversized outlines before rounding the count to f64.
        Self::regular_outline(sides, Dim::fixed(sides as f64), Dim::fixed(across))
    }

    /// Flat-to-flat polygon with editable side count and size.
    pub fn regular_dim(sides: impl Into<Dim<f64>>, across: impl Into<Dim<Length>>) -> Result<Self> {
        let (count, across) = (sides.into(), across.into());
        count
            .tag()
            .with(across.tag())
            .unmixed()
            .step("regular outline")?;
        let sides = crate::pattern::checked_count(&count)?;
        Self::regular_outline(sides, count, across)
    }

    fn regular_outline(sides: usize, count: Dim<f64>, across: Dim<Length>) -> Result<Self> {
        if sides < 3 {
            let reason = format!("an outline has at least 3 sides, not {sides}");
            return Err(Fault::new(FaultCode::BadCount, "regular outline", reason));
        }
        let made = kernel::Loop::regular(across.value().in_mm(), sides);
        Ok(
            Self::of_kernel(made.step("regular outline")?, "regular outline")?
                .authored(ProfileRecipe::Regular(count, across).outline()),
        )
    }

    /// The area inside
    pub fn area(&self) -> Area {
        Area::mm2(self.0.area())
    }

    /// The smallest box around it
    pub fn bounds(&self) -> Bounds2 {
        Bounds2(self.0.bounds())
    }

    /// Lays it on a plane in space, as an outline of a loft or the loop of a patch
    pub fn on(&self, plane: Plane) -> Wire {
        let recipe = match *self.1.outline {
            Outline::Unsupported => WireRecipe::Unsupported,
            Outline::Text(..) if self.1.tag() != ScopeTag::Literal => WireRecipe::Unsupported,
            Outline::Text(..) => WireRecipe::Literal,
            _ => freeform_topo::laid(&self.1, plane),
        };
        Wire(self.0.loops()[0].on(plane.0), recipe)
    }

    /// The area inside as a drawing
    pub fn drawing(&self) -> Drawing {
        Drawing(
            Arc::new((*self.0).clone().into()),
            Arc::new(DrawingRecipe {
                outer: self.1.clone(),
                holes: Vec::new(),
            }),
        )
    }

    /// The area inside without some holes, which lie apart from each other and from the outline
    pub fn with_holes(&self, holes: &[Self]) -> Result<Drawing> {
        let outlines = holes.iter().map(|h| h.0.loops()[0].clone()).collect();
        let p = kernel::Profile::with_holes(self.0.loops()[0].clone(), outlines).step("holes")?;
        Ok(Drawing(
            Arc::new(p.into()),
            Arc::new(DrawingRecipe {
                outer: self.1.clone(),
                holes: holes.iter().map(|h| h.1.clone()).collect(),
            }),
        ))
    }

    /// Moves it in its plane
    pub fn moved(&self, by: impl Into<Point2>) -> Result<Self> {
        self.moved_dim(by.into())
    }

    /// Moves it in its plane by lengths that can be formulas
    pub fn moved_dim(&self, by: impl Into<DimPoint2>) -> Result<Self> {
        let by = by.into();
        by.tag().unmixed().step("move")?;
        let way = V2::from(by.value());
        self.0
            .moved(Affine2::shift(way.x, way.y))
            .step("move")
            .map(|p| Self(Arc::new(p), self.1.moved(&by)))
    }

    /// Turns it counterclockwise around the origin
    pub fn turned(&self, angle: Angle) -> Result<Self> {
        self.0
            .moved(Affine2::turn(angle.in_degrees()))
            .step("turn")
            .map(|p| Self(Arc::new(p), LoopRecipe::new(Outline::Unsupported)))
    }

    /// The solid between the plane of the drawing and a height
    pub fn extrude(&self, height: Length) -> Result<Solid> {
        self.drawing().extrude(height)
    }

    /// The same with a height that can be a formula
    pub fn extrude_dim(&self, height: impl Into<Dim<Length>>) -> Result<Solid> {
        self.drawing().extrude_dim(height)
    }
}

impl From<Loop> for Drawing {
    fn from(outline: Loop) -> Self {
        outline.drawing()
    }
}

/// One or more areas with holes that do not touch each other. A drawing is never empty
#[derive(Clone, Debug)]
pub struct Drawing(
    pub(crate) Arc<kernel::Drawing>,
    pub(crate) Arc<DrawingRecipe>,
);

impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Digested for Drawing {
    fn digest_into(&self, d: &mut Digester) {
        let profiles = self.0.profiles();
        d.count(profiles.len());
        for profile in profiles {
            d.count(profile.loops().len());
            for outline in profile.loops() {
                d.count(outline.curves().len());
                for &curve in outline.curves() {
                    match curve {
                        kernel::Curve::Line { from, to } => {
                            d.text("line");
                            [from, to].digest_into(d);
                        }
                        kernel::Curve::Arc {
                            from,
                            to,
                            center,
                            u,
                            v,
                            start,
                            sweep,
                        } => {
                            d.text("arc");
                            [from, to, center, u, v].digest_into(d);
                            d.number(start);
                            d.number(sweep);
                        }
                        kernel::Curve::Bezier { from, a, b, to } => {
                            d.text("bezier");
                            [from, a, b, to].digest_into(d);
                        }
                    }
                }
            }
        }
    }
}

impl Digested for kernel::V2 {
    fn digest_into(&self, d: &mut Digester) {
        d.number(self.x);
        d.number(self.y);
    }
}

impl From<kernel::Drawing> for Drawing {
    fn from(drawing: kernel::Drawing) -> Self {
        Self(
            Arc::new(drawing),
            Arc::new(DrawingRecipe {
                outer: LoopRecipe::new(Outline::Unsupported),
                holes: Vec::new(),
            }),
        )
    }
}

fn inner(drawings: &[Drawing]) -> Vec<&kernel::Drawing> {
    drawings.iter().map(|d| &*d.0).collect()
}

impl Drawing {
    fn made(
        made: std::result::Result<kernel::Drawing, kernel::ShapeError>,
        step: &str,
    ) -> Result<Self> {
        made.step(step).map(Self::from)
    }

    /// The area of material
    pub fn area(&self) -> Area {
        Area::mm2(self.0.area())
    }

    /// The length of all outlines and holes together
    pub fn edge_length(&self) -> Length {
        Length::mm(self.0.edge_length())
    }

    /// The smallest box around it
    pub fn bounds(&self) -> Bounds2 {
        Bounds2(self.0.bounds())
    }

    /// How many separate areas it has
    pub fn area_count(&self) -> usize {
        self.0.profiles().len()
    }

    /// The smallest distance to another drawing, which is zero where they touch or overlap
    pub fn distance_to(&self, other: &Self) -> Result<Length> {
        let found = self.0.distance(&other.0).step("measure a distance");
        found.map(Length::mm)
    }

    /// Moves it in its plane
    pub fn moved(&self, by: impl Into<Point2>) -> Result<Self> {
        self.moved_dim(by.into())
    }

    /// Moves it in its plane by lengths that can be formulas
    pub fn moved_dim(&self, by: impl Into<DimPoint2>) -> Result<Self> {
        let by = by.into();
        by.tag().unmixed().step("move")?;
        let way = V2::from(by.value());
        let moved = self.0.moved(Affine2::shift(way.x, way.y)).step("move")?;
        Ok(Self(Arc::new(moved), Arc::new(self.1.moved(&by))))
    }

    /// Turns it counterclockwise around the origin
    pub fn turned(&self, angle: Angle) -> Result<Self> {
        Self::made(self.0.moved(Affine2::turn(angle.in_degrees())), "turn")
    }

    /// Mirrors it from left to right, so that x becomes -x
    pub fn mirrored(&self) -> Result<Self> {
        Self::made(self.0.moved(Affine2::scale(-1.0, 1.0)), "mirror")
    }

    /// Makes it so many times as large, seen from the origin
    pub fn scaled(&self, times: f64) -> Result<Self> {
        Self::made(self.0.moved(Affine2::scale(times, times)), "scale")
    }

    /// Moves the middle of its bounds to the origin
    pub fn centered(&self) -> Result<Self> {
        Self::made(self.0.centered(Point2::ORIGIN.into()), "center")
    }

    /// Everything in either drawing
    pub fn join(&self, other: &Self) -> Result<Self> {
        self.combine(other, ProfileBoolOp::Union)
    }

    /// What is left of it without the other
    pub fn cut(&self, other: &Self) -> Result<Self> {
        self.combine(other, ProfileBoolOp::Difference)
    }

    /// Everything in any of the drawings, in one step. At least one is needed
    ///
    /// The areas can come in another order than after one join after the other. Only the whole must
    /// not touch itself in a point, so this also joins what would do so on the way
    pub fn join_all(drawings: &[Self]) -> Result<Self> {
        Self::made(
            kernel::Drawing::join_all(&inner(drawings)),
            "join of drawings",
        )
    }

    /// What is left of it without any of the others, in one step. No others leave it unchanged
    ///
    /// It differs from one cut after the other as `join_all` does
    pub fn cut_all(&self, others: &[Self]) -> Result<Self> {
        Self::made(self.0.cut_all(&inner(others)), "cut of drawings")
    }

    /// The same areas with holes, each inside the material of one area and apart from its edges and
    /// from every other hole. No holes leave it unchanged
    ///
    /// [`cut_all`](Self::cut_all) takes away whatever is there, and so hides a hole that slid over an
    /// edge or into its neighbor. Here that is refused: with [`FaultCode::CrossesItself`] where a hole
    /// meets an edge or another hole, with [`FaultCode::StrayHole`] where it lies outside of the
    /// material, and with [`FaultCode::LoosePiece`] where it is a ring, whose middle would fall out
    ///
    /// A drawing with several areas makes as many holes, such as a row of slots
    ///
    /// ```
    /// use feruscad::{Loop, Point2, mm};
    ///
    /// let plate = Loop::rectangle(mm(40.0), mm(20.0))?.drawing().rounded(mm(3.0))?;
    /// let screw = Loop::circle(mm(2.0))?.drawing();
    /// let holes = [-15.0, 15.0].map(|x| screw.moved(Point2::new(mm(x), mm(0.0))));
    /// let holes = holes.into_iter().collect::<feruscad::Result<Vec<_>>>()?;
    /// assert_eq!(plate.with_holes(&holes)?.area_count(), 1);
    /// # Ok::<(), feruscad::Fault>(())
    /// ```
    pub fn with_holes(&self, holes: &[Self]) -> Result<Self> {
        let areas = || holes.iter().flat_map(|hole| hole.0.profiles());
        if let Some(ring) = areas().find(|area| area.loops().len() > 1) {
            let middle: Point2 = ring.loops()[1].curves()[0].at(0.0).into();
            let reason =
                "a hole has a hole of its own, so the material in its middle would hang on nothing";
            let fault = Fault::new(FaultCode::LoosePiece, "holes", reason);
            return Err(fault.at(FaultPlace::Drawing(middle)).hint(
                "leave out its inner outline, or use `cut` to keep the middle as an area of its own",
            ));
        }
        let outlines: Vec<kernel::Loop> = areas().map(|area| area.loops()[0].clone()).collect();
        let drawing = self.0.with_holes(&outlines).step("holes")?;
        let mut recipe = (*self.1).clone();
        recipe.holes.extend(holes.iter().map(|h| h.1.outer.clone()));
        Ok(Self(Arc::new(drawing), Arc::new(recipe)))
    }

    /// Everything that is in both
    pub fn common(&self, other: &Self) -> Result<Self> {
        self.combine(other, ProfileBoolOp::Intersection)
    }

    /// Moves all edges outward, or inward by a negative distance. Corners become round
    pub fn offset(&self, distance: Length) -> Result<Self> {
        self.offset_dim(distance, CornerJoin::Round)
    }

    /// Rounds all corners. A radius of zero leaves them sharp
    pub fn rounded(&self, radius: Length) -> Result<Self> {
        Self::made(
            self.0
                .cut_corners(CornerCut::Round(radius.in_mm()), |_| true),
            "round",
        )
    }

    /// Cuts all corners straight, between the points where an arc of the radius would touch
    pub fn beveled(&self, radius: Length) -> Result<Self> {
        Self::made(
            self.0
                .cut_corners(CornerCut::Bevel(radius.in_mm()), |_| true),
            "bevel",
        )
    }

    /// The solid between the plane of the drawing and a height, which may be below zero
    pub fn extrude(&self, height: Length) -> Result<Solid> {
        self.extrude_on(Plane::ground(), height)
    }

    /// The same with a height that can be a formula
    pub fn extrude_dim(&self, height: impl Into<Dim<Length>>) -> Result<Solid> {
        self.extrude_on_dim(Plane::ground(), height)
    }

    /// The same from a plane in space, along the side that it faces
    pub fn extrude_on(&self, plane: Plane, height: Length) -> Result<Solid> {
        self.extrude_on_dim(plane, height)
    }

    /// The same with a height that can be a formula
    pub fn extrude_on_dim(&self, plane: Plane, height: impl Into<Dim<Length>>) -> Result<Solid> {
        let height = height.into();
        self.1.tag().with(height.tag()).unmixed().step("extrude")?;
        let sheet = (*self.0).clone().on(plane.0);
        let rise = height.value().in_mm();
        let made = sheet.extrude(rise, Tolerance::STANDARD);
        let prism = Prism {
            drawing: Arc::clone(&self.0),
            plane: plane.0,
            height: rise,
        };
        Ok(Source::Extrude
            .described(made.step("extrude")?, SourceShape::Prism(prism))
            .with_recipe(RecordedSolid::Extrude {
                drawing: self.1.clone(),
                plane: plane.0,
                height,
            }))
    }

    /// The solid that the drawing passes over when it turns around an axis in the plane, where it
    /// lies on one side of the axis
    ///
    /// Less than a full turn goes counterclockwise, seen from the tip of the axis
    pub fn revolve_on(&self, plane: Plane, axis: impl Into<Axis>, angle: Angle) -> Result<Solid> {
        self.revolve_on_dim(plane, axis, angle)
    }

    /// Revolve the drawing by an angle that can be a formula.
    pub fn revolve_on_dim(
        &self,
        plane: Plane,
        axis: impl Into<Axis>,
        angle: impl Into<Dim<Angle>>,
    ) -> Result<Solid> {
        let angle = angle.into();
        self.1.tag().with(angle.tag()).unmixed().step("revolve")?;
        let Axis { through, direction } = axis.into();
        let axis = kernel::Axis {
            through: through.into(),
            direction: direction.0,
        };
        let sheet = (*self.0).clone().on(plane.0);
        let degrees = angle.value().in_degrees();
        let made = sheet.revolve(axis, degrees, Tolerance::STANDARD);
        let turned = Turned {
            drawing: Arc::clone(&self.0),
            plane: plane.0,
            axis,
            degrees,
        };
        Ok(Source::Revolve
            .described(made.step("revolve")?, SourceShape::Turned(turned))
            .with_shape(ShapeRecipe::Revolve {
                drawing: self.1.clone(),
                plane: plane.0,
                axis,
                angle,
            }))
    }
}
