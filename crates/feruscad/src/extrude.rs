//! Prisms that twist, lean or end on another solid, holes with leaning walls, and lofts

use std::sync::Arc;

use feruscad_files::{History, Prism};
use feruscad_kernel::{self as kernel, CornerJoin, SweepError, Tolerance};
use feruscad_units::{Angle, Length};

use crate::drawing::Drawing;
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::operation::{Source, SourceShape, Transform};
use crate::parametric::{AdvancedShape, Dim, ScopeTag, ShapeRecipe, SolidRecipe};
use crate::place::Plane;
use crate::point::Point3;
use crate::solid::Solid;
use crate::sweep::SweptStep;

/// What a prism does on the way up. Everything is centered on the origin of the plane
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtrudeOptions {
    /// Turn over the whole height, counterclockwise seen from the end
    pub twist: Angle,
    /// The size of the end compared with the start
    pub end_scale: f64,
    /// Whether that size is reached slowly at both ends, with straight walls there, or at an even
    /// rate
    pub is_eased: bool,
    /// How far every wall leans into the material. A negative angle widens the shape
    pub taper: Angle,
    /// Length on the other side of the plane. Taper, twist and scale start from the lower end
    pub back: Length,
}

impl Default for ExtrudeOptions {
    fn default() -> Self {
        Self {
            twist: Angle::ZERO,
            end_scale: 1.0,
            is_eased: false,
            taper: Angle::ZERO,
            back: Length::ZERO,
        }
    }
}

/// How deep a hole with the outline of a drawing goes, and how its walls stand
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PunchOptions {
    /// How deep, or all the way through when left out
    pub depth: Option<Length>,
    /// How far the walls lean inward on the way down. The hole gets narrower, or wider when
    /// negative, as a dovetail needs
    pub draft: Angle,
}

/// How the walls of a loft run through its drawings
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LoftCourse {
    /// Straight from drawing to drawing
    #[default]
    Ruled,
    /// On smooth curves through all of them
    ///
    /// Between two drawings of one size a smooth wall swells before it leans in to the next one
    Smooth {
        /// How far the walls may leave the range of the drawings: wider or narrower than all of
        /// them, farther to the side, or past the first or the last one
        bulge: Length,
    },
}

/// What a loft does between and beyond its drawings
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoftOptions {
    /// How the walls run
    pub course: LoftCourse,
    /// A tip before the first drawing
    pub start_point: Option<Point3>,
    /// A tip after the last drawing
    pub end_point: Option<Point3>,
}

impl Drawing {
    /// The solid from a plane up to a height that may twist, taper and change its size on the way
    ///
    /// Areas that grow into each other become one body. A wall that would close the shape above is
    /// refused
    pub fn extrude_shaped(
        &self,
        plane: Plane,
        height: Length,
        options: &ExtrudeOptions,
    ) -> Result<Solid> {
        let settings = options;
        let is_prism = options.twist == Angle::ZERO
            && options.end_scale == 1.0
            && options.taper == Angle::ZERO;
        let options = kernel::ExtrudeOptions {
            twist: options.twist.in_degrees(),
            end_scale: options.end_scale,
            law: if options.is_eased {
                kernel::ScaleLaw::SCurve
            } else {
                kernel::ScaleLaw::Linear
            },
            taper: options.taper.in_degrees(),
            back: options.back.in_mm(),
            tolerance: Tolerance::STANDARD,
        };
        let sheet = (*self.0).clone().on(plane.0);
        let made = sheet
            .extrude_shaped(height.in_mm(), &options)
            .swept(Source::ShapedExtrude)?;
        let recorded = |made: Solid| made.of_shaped_extrude(&self.1, plane, height, settings);
        if !is_prism {
            return recorded(made);
        }
        let from = plane.0.normal().vector() * -options.back;
        let start = plane.0.at(plane.0.origin() + from);
        let prism = Prism {
            drawing: Arc::clone(&self.0),
            plane: start.step("shaped extrude")?,
            height: options.back + height.in_mm(),
        };
        recorded(Source::ShapedExtrude.described(made.0, SourceShape::Prism(prism)))
    }

    /// The solid from a plane up to a height, with a flat bevel of 45 degrees along all edges of
    /// both ends
    pub fn extrude_beveled(&self, plane: Plane, height: Length, bevel: Length) -> Result<Solid> {
        self.extrude_beveled_dim(plane, height, bevel)
    }

    /// Bevel both ends with editable height and bevel size.
    pub fn extrude_beveled_dim(
        &self,
        plane: Plane,
        height: impl Into<Dim<Length>>,
        bevel: impl Into<Dim<Length>>,
    ) -> Result<Solid> {
        let (height, bevel) = (height.into(), bevel.into());
        self.1
            .tag()
            .with(height.tag())
            .with(bevel.tag())
            .unmixed()
            .step("beveled extrude")?;
        let sheet = (*self.0).clone().on(plane.0);
        let made = sheet
            .extrude_beveled(
                height.value().in_mm(),
                bevel.value().in_mm(),
                Tolerance::STANDARD,
            )
            .swept(Source::BeveledExtrude)?;
        Ok(
            made.with_shape(ShapeRecipe::advanced(AdvancedShape::BeveledExtrude {
                drawing: self.1.clone(),
                plane,
                height,
                bevel,
            })),
        )
    }

    /// The solid from a plane to wherever its walls meet another solid, such as a post under a
    /// slanted roof
    ///
    /// The end goes on for `into` in the material, so that a join with the solid makes one piece,
    /// and 0.2 mm do well. With a length below zero it stays that far below the surface, for a part
    /// of its own. That gap is measured along the way, so beside a face that leans by 45 degrees it
    /// is only 0.7 times as wide. All of the drawing has to start in the open
    pub fn extrude_to(&self, plane: Plane, solid: &Solid, into: Length) -> Result<Solid> {
        self.extrude_to_dim(plane, solid, into)
    }

    /// Extrude up to another solid with a formula for the overlap.
    pub fn extrude_to_dim(
        &self,
        plane: Plane,
        solid: &Solid,
        into: impl Into<Dim<Length>>,
    ) -> Result<Solid> {
        let into = into.into();
        self.1
            .tag()
            .with(solid.recipe().tag())
            .with(into.tag())
            .unmixed()
            .step("extrude to")?;
        let sheet = (*self.0).clone().on(plane.0);
        sheet
            .extrude_to(&solid.0, into.value().in_mm(), Tolerance::STANDARD)
            .map(|s| {
                Transform::ExtrudeTo
                    .on(solid, [])
                    .with(self)
                    .with(&(plane, into.value()))
                    .finish(s)
                    .wave(
                        crate::parametric::Wave::ExtrudeTo(plane.0, self.1.clone(), into),
                        &[solid],
                    )
            })
            .map_err(|e| Fault::of_sweep("extrude up to a solid", e, None))
    }
}

/// Holes with the outline of a drawing, and lofts
impl Solid {
    /// Cuts a drawing into the solid, from its plane against the side that the plane faces
    ///
    /// The material above the plane stays. With a draft every wall leans by the same angle.
    /// Rounded corners and short edges may end on the way down. A hole that would close up or come
    /// apart above its bottom is refused
    pub fn punch(&self, drawing: &Drawing, plane: Plane, options: &PunchOptions) -> Result<Self> {
        self.punched(drawing, plane, options, options.depth.map(Dim::fixed))
    }

    /// Cuts a drawing into the solid as [`punch`](Self::punch) does, without a draft and so deep,
    /// which can be a formula
    pub fn punch_dim(
        &self,
        drawing: &Drawing,
        plane: Plane,
        depth: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let depth = depth.into();
        let options = PunchOptions {
            depth: Some(depth.value()),
            ..PunchOptions::default()
        };
        self.punched(drawing, plane, &options, Some(depth))
    }

    fn punched(
        &self,
        drawing: &Drawing,
        plane: Plane,
        options: &PunchOptions,
        depth: Option<Dim<Length>>,
    ) -> Result<Self> {
        let deep = depth.as_ref().map_or(ScopeTag::Literal, Dim::tag);
        drawing.1.tag().with(deep).unmixed().step("punch")?;
        let arguments = (plane, (options.depth, options.draft));
        let options = kernel::PunchOptions {
            depth: options.depth.map(Length::in_mm),
            draft: options.draft.in_degrees(),
            join: CornerJoin::Round,
            tolerance: Tolerance::STANDARD,
        };
        let sheet = (*drawing.0).clone().on(plane.0);
        let made = self.0.punch(&sheet, &options).step("punch")?;
        if options.draft != 0.0 {
            return Ok(Transform::Punch
                .on(self, [])
                .with(drawing)
                .with(&arguments)
                .named(made, "punch with a draft"));
        }
        // the way to the far corner is more than any part of the solid needs
        let reach = || {
            let room = self.0.bounds();
            let far = |p: kernel::V3| (p - plane.0.origin()).len();
            far(room.low) + far(room.high) + room.size().len()
        };
        let prism = Prism {
            drawing: Arc::clone(&drawing.0),
            plane: plane.0,
            height: -options.depth.unwrap_or_else(reach),
        };
        Ok(self
            .less(
                made,
                vec![History::prism(prism)],
                Transform::Punch.on(self, []).with(drawing).with(&arguments),
            )
            .with_recipe(SolidRecipe::Punch {
                base: self.recipe().clone(),
                drawing: drawing.1.clone(),
                plane: plane.0,
                depth,
            }))
    }

    /// The solid through drawings on planes, with straight or smooth walls and an optional tip at
    /// either end
    ///
    /// Each area goes to the area of the next drawing that lies most like it, and so does each
    /// hole. Outlines with the same kinds of edges join edge by edge, turned to where they fit
    /// best. Others join by the part of the way around, and all of their corners stay. Every
    /// drawing needs the same number of areas, with the same number of holes in each.
    ///
    /// [`FreeSurface::loft`](crate::FreeSurface::loft) also follows guides, and can be told in which
    /// direction the walls leave the first and the last outline
    pub fn loft(sections: &[(Drawing, Plane)], options: &LoftOptions) -> Result<Self> {
        Self::loft_dim(
            &sections
                .iter()
                .map(|(d, p)| (d.clone(), (*p).into()))
                .collect::<Vec<_>>(),
            options,
        )
    }

    /// Loft through symbolic elevations. Fixed planes can be passed with `.into()`.
    pub fn loft_dim(
        sections: &[(Drawing, crate::DimPlane)],
        options: &LoftOptions,
    ) -> Result<Self> {
        let step = "loft";
        ScopeTag::all(sections.iter().map(|(d, p)| {
            d.1.tag()
                .with(p.height.as_ref().map_or(ScopeTag::Literal, Dim::tag))
        }))
        .unmixed()
        .step(step)?;

        let sheets: Vec<kernel::Sheet> = sections
            .iter()
            .map(|(drawing, plane)| (*drawing.0).clone().on(plane.plane.0))
            .collect();
        let [first, others @ ..] = &sheets[..] else {
            return Err(Fault::new(
                FaultCode::EmptyList,
                step,
                "there is no drawing to start from",
            ));
        };
        let tip = |p: Point3| p.into();
        let course = match options.course {
            LoftCourse::Ruled => kernel::LoftCourse::Ruled,
            LoftCourse::Smooth { bulge } => kernel::LoftCourse::Smooth {
                bulge: bulge.in_mm(),
            },
        };
        let made = first.loft(
            others,
            &kernel::LoftOptions {
                course,
                start_point: options.start_point.map(tip),
                end_point: options.end_point.map(tip),
                tolerance: Tolerance::STANDARD,
            },
        );
        made.map(|s| {
            let made = Source::Loft.make(s);
            if *options != LoftOptions::default() {
                return made;
            }
            made.with_shape(ShapeRecipe::Loft(
                sections
                    .iter()
                    .map(|(d, p)| (d.1.clone(), p.clone()))
                    .collect(),
            ))
        })
        .map_err(|e| match (e, options.course) {
            (SweepError::Bulges { by, .. }, LoftCourse::Smooth { bulge }) => {
                Fault::of_sweep(step, e, None).measured(Length::mm(by), bulge)
            }
            (SweepError::Mismatch, _) => Fault::of_sweep(step, e, None)
                .hint("give a second drawing or a tip, and all drawings as many areas and holes"),
            (e, _) => Fault::of_sweep(step, e, None),
        })
    }
}
