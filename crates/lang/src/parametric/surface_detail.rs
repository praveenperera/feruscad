//! Skins, projected drawings, grips, textures and inlays.
mod heights;

use super::{
    Binary, Binding, Expr, Formula, IntentKind, Key, Kind, Lower, Node, Outcome, Resolved, Span,
    Target, Value, expand, sketch::is_zero, solid::FeatureNames,
};
use feruscad::{Length, Texture, TextureSpan};
use feruscad_files::parametric::surface_detail::{
    AlongSkin, DetailSide, GripLean, GripSpec, GripStop, HeightScale, InlayHold, InlayPiece,
    InlayPlace, PlannedDrawing, PlannedHeightMap, PlannedProjection, PlannedSkin, PlannedText,
    SkinReach, SkinSource, SurfaceDetail, TextureOpen, TextureReach, TextureSide, TextureSpec,
};
use feruscad_files::parametric::{Boolean, Parameters};
use feruscad_kernel::{MOST_STRETCH, TextAlign};
use feruscad_units::Dimension;

/// The calls that make a height map out of rows
pub(super) const MAPS: [&str; 2] = ["height_map", "stretched_height_map"];

/// The most heights that stay a list, which other sizes can use too
const MOST_LISTED: usize = 1024;
/// Drawings inside of one another, below what a project file takes
const MOST_NESTED: usize = 15;

// The fields of the records that these operations return
const SOLID: &str = "detailed_solid";
const BODY: &str = "inlaid_body";
const INLAY: &str = "inlaid_piece";
const WHOLE: &str = "whole_skin_face";
/// The whole skin, a share of its length, and a length on top
const ALONG: &str = "along_skin";

/// A field of a record that a detail or a search for a skin returned
pub(super) fn field(target: &Resolved, name: &str) -> Option<Kind> {
    let field = match (target.value.call(), name) {
        (
            "gripped" | "raised_texture" | "engraved_texture" | "raised_along" | "engraved_along",
            "solid",
        ) => SOLID,
        ("inlaid" | "inlaid_along", "body") => BODY,
        ("inlaid" | "inlaid_along", "inlay") => INLAY,
        ("whole_skin_at", "skin") => WHOLE,
        ("whole_skin_at", "length") => {
            return Some(along(target.clone(), Formula::number(1.), Formula::mm(0.)));
        }
        _ => return None,
    };
    Some(Kind::Call(field, vec![Some(target.clone())]))
}

fn along(skin: Resolved, share: Formula, plus: Formula) -> Kind {
    let span = skin.written;
    let size = |f| {
        Some(Resolved {
            written: span,
            value: Node::synthetic(span, Kind::Scalar(f)).into(),
        })
    };
    Kind::Call(ALONG, vec![Some(skin), size(share), size(plus)])
}

/// The solid without the names that were given to its faces
fn unnamed(mut solid: &Node) -> Option<&Node> {
    while matches!(solid.call(), "named" | "with_new_faces_named") {
        solid = solid.arg(0)?;
    }
    Some(solid)
}

fn is_same_solid(a: &Node, b: &Node) -> Option<bool> {
    let (a, b) = (unnamed(a)?, unnamed(b)?);
    // each use of a field stands at a place of its own
    let same_field = matches!(a.call(), SOLID | BODY | INLAY)
        && a.call() == b.call()
        && a.arg(0)?.site() == b.arg(0)?.site();
    Some(same_field || a.site() == b.site())
}

/// The solids of a chain so far, each with the name of the step that made it
pub(super) type Past<'a> = [(&'a Node, Key)];

impl Node {
    /// Whether it is a length that follows a whole skin
    pub(super) fn is_along_skin(&self) -> bool {
        self.call() == ALONG
    }

    /// The solid that this detail goes onto
    pub(super) fn detail_base(&self) -> Option<&Node> {
        match self.call() {
            "raised" | "engraved" | "pierced" => self.arg(0),
            SOLID | BODY | INLAY => self.arg(0)?.arg(0),
            _ => None,
        }
    }

    pub(super) fn detail(
        &self,
        past: &Past<'_>,
        depth: usize,
        names: &mut FeatureNames,
    ) -> Option<SurfaceDetail> {
        let made = match self.call() {
            SOLID | BODY | INLAY => self.arg(0)?,
            _ => self,
        };
        let on = |names| made.arg(2)?.planned_skin(past, depth, names);
        let drawing = || made.arg(1)?.planned_drawing(MOST_NESTED);
        Some(match made.call() {
            "raised" | "engraved" if !made.extra(4) => SurfaceDetail::Drawn {
                drawing: drawing()?,
                on: on(names)?,
                side: made.detail_side(),
                depth: made.arg(3)?.length()?,
            },
            "pierced" if !made.extra(3) => SurfaceDetail::Pierced {
                drawing: drawing()?,
                on: on(names)?,
            },
            "raised_along" | "engraved_along" if !made.extra(5) => SurfaceDetail::Along {
                drawing: drawing()?,
                by: made.projection(4)?,
                side: made.detail_side(),
                depth: made.arg(3)?.length()?,
            },
            "gripped" if !made.extra(8) => SurfaceDetail::Grip {
                on: made.arg(1)?.planned_skin(past, depth, names)?,
                grip: Box::new(made.grip()?),
            },
            "raised_texture" if !made.extra(9) => SurfaceDetail::Texture {
                map: made.arg(1)?.height_map()?,
                on: on(names)?,
                side: TextureSide::Raised,
                texture: Box::new(made.texture()?),
            },
            "engraved_texture" if !made.extra(10) => SurfaceDetail::Texture {
                map: made.arg(1)?.height_map()?,
                on: on(names)?,
                side: TextureSide::Engraved(match made.arg(9) {
                    None => TextureOpen::None,
                    Some(open) => match open.call() {
                        "None" => TextureOpen::None,
                        "Low" => TextureOpen::Low,
                        "High" => TextureOpen::High,
                        "Both" => TextureOpen::Both,
                        _ => return None,
                    },
                }),
                texture: Box::new(made.texture()?),
            },
            "inlaid" | "inlaid_along" => {
                let is_along = made.call() == "inlaid_along";
                if made.extra(if is_along { 6 } else { 5 }) {
                    return None;
                }
                SurfaceDetail::Inlay {
                    drawing: drawing()?,
                    place: if is_along {
                        InlayPlace::Along(made.projection(5)?)
                    } else {
                        InlayPlace::On(Box::new(on(names)?))
                    },
                    depth: made.arg(3)?.length()?,
                    hold: match made.arg(4) {
                        None => InlayHold::Bonded,
                        Some(fit) => match fit.call() {
                            "Bonded" => InlayHold::Bonded,
                            "Lip" => InlayHold::Lip {
                                width: fit.arg(0)?.length()?,
                                below: fit.arg(1)?.length()?,
                            },
                            "Gap" => InlayHold::Gap(fit.arg(0)?.length()?),
                            _ => return None,
                        },
                    },
                    piece: if self.call() == INLAY {
                        InlayPiece::Inlay
                    } else {
                        InlayPiece::Body
                    },
                }
            }
            _ => return None,
        })
    }

    fn detail_side(&self) -> DetailSide {
        match self.call() {
            "raised" | "raised_along" => DetailSide::Raised,
            _ => DetailSide::Engraved,
        }
    }

    fn projection(&self, stretch: usize) -> Option<PlannedProjection> {
        Some(PlannedProjection {
            from: self.arg(2)?.plane()?,
            stretch: match self.arg(stretch) {
                Some(most) => most.scalar()?,
                None => Formula::number(MOST_STRETCH),
            },
        })
    }

    fn planned_skin(
        &self,
        past: &Past<'_>,
        depth: usize,
        names: &mut FeatureNames,
    ) -> Option<PlannedSkin> {
        let (found, reach) = match self.call() {
            WHOLE => (self.arg(0)?, SkinReach::Whole),
            "skin_at" => (self, SkinReach::Face),
            _ => return None,
        };
        // a place on a free surface has the same name, and two numbers where this has a point
        let at = found.arg(1)?.coords::<3>()?;
        if found.extra(3) {
            return None;
        }
        let of = found.arg(0)?;
        let mut stage = None;
        for (back, (solid, name)) in past.iter().rev().enumerate() {
            if is_same_solid(solid, of)? {
                stage = Some((back, name));
                break;
            }
        }
        Some(PlannedSkin {
            of: match stage {
                Some((0, _)) => SkinSource::Current,
                Some((_, name)) => SkinSource::Feature(name.clone()),
                None => SkinSource::Solid(Box::new(of.surface_expr(depth, names)?)),
            },
            at,
            up: found.arg(2)?.direction()?,
            reach,
        })
    }

    /// A length of its own, or one that follows this skin
    fn along_skin(&self, on: &Node) -> Option<AlongSkin<Formula>> {
        if !self.is_along_skin() {
            return self.length().map(AlongSkin::Length);
        }
        if on.call() != WHOLE || on.arg(0)?.site() != self.arg(0)?.site() {
            return None;
        }
        Some(AlongSkin::OfSkin {
            share: self.arg(1)?.scalar()?,
            plus: self.arg(2)?.scalar()?,
        })
    }

    fn grip(&self) -> Option<GripSpec<Formula>> {
        let usual = feruscad::Grip::new(Length::ZERO);
        let lean = match self.arg(3) {
            Some(pattern) => match pattern.call() {
                "Straight" => GripLean::Straight,
                "Diagonal" => GripLean::Diagonal(pattern.arg(0)?.scalar()?),
                "Diamond" => GripLean::Diamond(pattern.arg(0)?.scalar()?),
                _ => return None,
            },
            None => match usual.pattern {
                feruscad::GripPattern::Straight => GripLean::Straight,
                feruscad::GripPattern::Diagonal(angle) => GripLean::Diagonal(Formula::fixed(angle)),
                feruscad::GripPattern::Diamond(angle) => GripLean::Diamond(Formula::fixed(angle)),
            },
        };
        let stop = |n, usual| {
            Some(match self.arg(n) {
                Some(end) => match end.call() {
                    "RunOut" => GripStop::RunOut(end.arg(0)?.length()?),
                    "Open" => GripStop::Open,
                    _ => return None,
                },
                None => match usual {
                    feruscad::GripEnd::RunOut(run) => GripStop::RunOut(Formula::fixed(run)),
                    feruscad::GripEnd::Open => GripStop::Open,
                },
            })
        };
        Some(GripSpec {
            lean,
            pitch: self.length_or(4, Formula::fixed(usual.pitch))?,
            depth: self.length_or(5, Formula::fixed(usual.depth))?,
            length: self.arg(2)?.along_skin(self.arg(1)?)?,
            low: stop(6, usual.low)?,
            high: stop(7, usual.high)?,
        })
    }

    fn texture(&self) -> Option<TextureSpec<Formula>> {
        let usual = Texture::new(TextureSpan::Around(1), Length::ZERO);
        let span = self.arg(3)?;
        Some(TextureSpec {
            span: match span.call() {
                "Width" => TextureReach::Width(span.arg(0)?.length()?),
                "Around" => TextureReach::Around(span.arg(0)?.scalar()?),
                _ => return None,
            },
            height: self.arg(4)?.along_skin(self.arg(2)?)?,
            relief: self.length_or(5, Formula::fixed(usual.relief))?,
            cell: self.length_or(6, Formula::fixed(usual.cell))?,
            fade: self.length_or(7, Formula::fixed(usual.fade))?,
            most_triangles: match self.arg(8) {
                Some(most) => most.scalar()?,
                None => Formula::number(usual.most_triangles as f64),
            },
        })
    }

    fn height_map(&self) -> Option<PlannedHeightMap> {
        let scale = match self.call() {
            "height_map" => HeightScale::Unit,
            "stretched_height_map" => HeightScale::Stretched,
            _ => return None,
        };
        let rows = self.arg(0)?;
        if let Kind::Heights(rows) = &rows.kind {
            return PlannedHeightMap::fixed(rows, scale).ok();
        }
        let rows = rows.height_rows()?;
        let numbers: Option<Vec<Vec<_>>> = rows
            .iter()
            .map(|row| row.iter().map(fixed).collect())
            .collect();
        match numbers {
            Some(numbers) => PlannedHeightMap::fixed(&numbers, scale),
            None => PlannedHeightMap::driven(rows, scale),
        }
        .ok()
    }

    fn height_rows(&self) -> Option<Vec<Vec<Formula>>> {
        self.items()?
            .iter()
            .map(|row| row.items()?.iter().map(|height| height.scalar()).collect())
            .collect()
    }

    fn planned_drawing(&self, depth: usize) -> Option<PlannedDrawing> {
        let next = depth.checked_sub(1)?;
        let inner = || self.arg(0)?.planned_drawing(next);
        Some(match self.call() {
            "draw" if !self.extra(4) => {
                let (Kind::Font(font), Kind::Text(text)) = (&self.arg(0)?.kind, &self.arg(1)?.kind)
                else {
                    return None;
                };
                PlannedDrawing::Text(PlannedText {
                    text: text.clone(),
                    font: font.as_slice().into(),
                    size: self.arg(2)?.length()?,
                    align: match self.arg(3).map(Node::call) {
                        None | Some("Left") => TextAlign::Left,
                        Some("Center") => TextAlign::Center,
                        Some("Right") => TextAlign::Right,
                        Some(_) => return None,
                    },
                })
            }
            "drawing" => inner()?,
            "centered" if !self.extra(1) => PlannedDrawing::Centered(Box::new(inner()?)),
            "moved" if !self.extra(2) => {
                let by = self.arg(1)?.coords::<2>()?;
                let drawing = inner()?;
                if by.iter().all(is_zero) {
                    drawing
                } else {
                    PlannedDrawing::Moved {
                        drawing: Box::new(drawing),
                        by,
                    }
                }
            }
            "join" | "cut" | "common" if !self.extra(2) => {
                let mut first = self;
                let mut others = vec![];
                while first.call() == self.call() && !first.extra(2) {
                    others.push(first.arg(1)?.planned_drawing(next)?);
                    first = first.arg(0)?;
                    if others.len() > expand::MAX_ITEMS {
                        return None;
                    }
                }
                others.push(first.planned_drawing(next)?);
                others.reverse();
                PlannedDrawing::Combined {
                    op: match self.call() {
                        "join" => Boolean::Join,
                        "cut" => Boolean::Cut,
                        _ => Boolean::Common,
                    },
                    drawings: others,
                }
            }
            _ => PlannedDrawing::Sketch(Box::new(self.profile_sketch()?)),
        })
    }
}

impl Lower<'_> {
    /// Arithmetic with the length of a whole skin, which only a rebuild knows
    pub(super) fn along_whole_skin(&self, a: &Node, op: Binary, b: &Node) -> Option<Kind> {
        let parts = |own: &Node| {
            if !own.is_along_skin() {
                return None;
            }
            let (share, plus) = (own.arg(1)?.scalar()?, own.arg(2)?.scalar()?);
            Some((own.argument(0)?.clone(), share, plus))
        };
        let factor = |own: &Node| {
            let times = own.scalar()?;
            (self.dimension(&times)? == Dimension::NONE).then_some(times)
        };
        let (skin, share, plus) = match (parts(a), op, parts(b)) {
            (Some((skin, p, x)), Binary::Add | Binary::Subtract, Some((other, q, y))) => {
                if skin.value.site() != other.value.site() {
                    return None;
                }
                match op {
                    Binary::Add => (skin, p + q, x + y),
                    _ => (skin, p - q, x - y),
                }
            }
            (Some((skin, p, x)), Binary::Add, None) => (skin, p, x + b.length()?),
            (Some((skin, p, x)), Binary::Subtract, None) => (skin, p, x - b.length()?),
            (None, Binary::Add, Some((skin, q, y))) => (skin, q, a.length()? + y),
            (None, Binary::Subtract, Some((skin, q, y))) => (skin, -q, a.length()? - y),
            (Some((skin, p, x)), Binary::Multiply, None) => {
                let times = factor(b)?;
                (skin, p * times.clone(), x * times)
            }
            (None, Binary::Multiply, Some((skin, q, y))) => {
                let times = factor(a)?;
                (skin, times.clone() * q, times * y)
            }
            (Some((skin, p, x)), Binary::Divide, None) => {
                let by = factor(b)?;
                (skin, p / by.clone(), x / by)
            }
            _ => return None,
        };
        (expand::fits(&share) && expand::fits(&plus)).then(|| along(skin, share, plus))
    }

    /// The value of a `let`. One that a height map reads has more numbers than formulas can hold
    pub(super) fn bound_value(&mut self, binding: &Binding) -> (Value, bool) {
        if let Target::Name(name) = &binding.target
            && self.maps.contains(&name.span)
        {
            return (self.map_rows(&binding.value), false);
        }
        self.measured(&binding.value)
    }

    /// A height map, before its rows get formulas
    pub(super) fn height_map_call(
        &mut self,
        name: &'static str,
        slots: &[Option<&Expr>],
        span: Span,
    ) -> Option<Value> {
        if !MAPS.contains(&name) {
            return None;
        }
        let rows = (*slots.first()?)?;
        let value = self.map_rows(rows);
        let rows = Resolved {
            written: rows.span,
            value,
        };
        Some(self.node(span, Kind::Call(name, vec![Some(rows)])))
    }

    /// Rows of numbers where no parameter changes them, and otherwise of formulas
    fn map_rows(&mut self, rows: &Expr) -> Value {
        let Some(own) = heights::Heights::of(self, rows) else {
            return self.attempt(rows);
        };
        let count: usize = own.rows.iter().map(Vec::len).sum();
        if count <= MOST_LISTED {
            let value = self.attempt(rows);
            if value.height_rows().is_some() {
                return value;
            }
        }
        if own.is_held {
            let why = format!(
                "line {}: a height map of {count} numbers keeps those of the parameters that it was \
                 made with",
                self.source.place(rows.span.start).line
            );
            self.transfer(
                self.active.clone(),
                IntentKind::Equations,
                Outcome::Fixed,
                why,
            );
        }
        self.node(rows.span, Kind::Heights(own.rows.into()))
    }
}

/// The value of a formula without a parameter in it
fn fixed(formula: &Formula) -> Option<f64> {
    if !formula.is_fixed() {
        return None;
    }
    Some(Parameters::default().value_of(formula).ok()?.value)
}
