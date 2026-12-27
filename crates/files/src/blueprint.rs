//! Flat drawings in layers, before they become a DXF or an SVG file
//!
//! Both writers take their shapes from here, so what is a circle in one file is a circle in the
//! other

mod layer_name;

use std::collections::HashSet;

use feruscad_kernel::{Bounds2, Chain, Curve, CurveKind, Drawing, Loop, Path, V2, v2};
use thiserror::Error;

use crate::PartName;

pub use layer_name::{LayerName, LayerNameError};

/// A flat drawing that can go into a file, in millimeters and with y up
///
/// It has at least one layer, every layer shows something, and no two layers have one name
#[derive(Clone, Debug, PartialEq)]
pub struct Blueprint {
    title: PartName,
    layers: Vec<Layer>,
}

/// Why shapes are no drawing for a file
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BlueprintError {
    /// Nothing to draw
    #[error("there is nothing to draw")]
    Empty,
    /// Two layers with one name. Programs that read DXF files take `Cut` and `cut` for the same
    #[error("two layers have the name {0}, and upper and lower case count as the same")]
    NameTaken(LayerName),
}

/// A part of a drawing with a name of its own
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    name: LayerName,
    content: Content,
}

#[derive(Clone, Debug, PartialEq)]
enum Content {
    /// Material with holes in it
    Areas {
        areas: Vec<Area>,
        /// Open marks on the same layer must stay separate from the filled contours
        marks: Vec<Shape>,
        /// Where the holes go, which may be the layer itself
        holes: LayerName,
    },
    Lines {
        shapes: Vec<Shape>,
        purpose: LinePurpose,
    },
}

/// One piece of material
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Area {
    pub(crate) outline: Shape,
    pub(crate) holes: Vec<Shape>,
}

/// What lines on a layer are for, when they are not the edge of something
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinePurpose {
    /// Cut through, like an outline
    Cut,
    /// Mark the surface
    Engrave,
    /// Bend here
    Fold,
    /// Only for people to read. A DXF file marks the layer as one that is not printed
    Construction,
}

/// What a machine or a person does with the lines of a layer
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Purpose {
    Outline,
    Hole,
    Lines(LinePurpose),
}

/// The simplest figure that says what was drawn
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    Circle {
        center: V2,
        radius: f64,
    },
    /// A whole ellipse, as one arc for DXF and as the loop of two for SVG
    Ellipse {
        arc: Curve,
        outline: Loop,
    },
    Closed(Loop),
    Open(Path),
}

/// The shapes of one name and one purpose
#[derive(Clone, Debug)]
pub(crate) struct Strokes<'a> {
    pub(crate) name: &'a LayerName,
    pub(crate) purpose: Purpose,
    pub(crate) shapes: Vec<&'a Shape>,
}

impl Blueprint {
    /// Puts layers together. They stay in their order
    pub fn new(title: PartName, layers: Vec<Layer>) -> Result<Self, BlueprintError> {
        if layers.is_empty() {
            return Err(BlueprintError::Empty);
        }
        // the names that somebody chose come first, as an error should tell about those
        let own = layers.iter().map(|l| &l.name);
        let mut known: HashSet<String> = HashSet::new();
        for name in own.chain(layers.iter().filter_map(Layer::holes_name)) {
            if !known.insert(name.folded()) {
                return Err(BlueprintError::NameTaken(name.clone()));
            }
        }
        Ok(Self { title, layers })
    }

    /// What the drawing is called
    pub fn title(&self) -> &PartName {
        &self.title
    }

    /// The layers in order
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The smallest box around everything
    pub fn bounds(&self) -> Bounds2 {
        let strokes = self.strokes();
        let boxes = strokes.iter().flat_map(|s| &s.shapes).map(|s| s.bounds());
        boxes
            .reduce(Bounds2::join)
            .expect("every layer has a shape")
    }

    /// Everything as lines, with the holes of an area before its outline. A machine that cuts in the
    /// order of the file then finishes the holes while the sheet still holds the part
    pub(crate) fn strokes(&self) -> Vec<Strokes<'_>> {
        let mut out = Vec::with_capacity(2 * self.layers.len());
        for layer in &self.layers {
            let name = &layer.name;
            match &layer.content {
                Content::Lines { shapes, purpose } => out.push(Strokes {
                    name,
                    purpose: Purpose::Lines(*purpose),
                    shapes: shapes.iter().collect(),
                }),
                Content::Areas {
                    areas,
                    holes,
                    marks,
                } => {
                    let mut inside: Vec<&Shape> = areas.iter().flat_map(|a| &a.holes).collect();
                    let around = areas.iter().map(|a| &a.outline);
                    let mut outlines = Vec::new();
                    if holes == name {
                        outlines.append(&mut inside);
                    }
                    outlines.extend(around);
                    outlines.extend(marks);
                    if !inside.is_empty() {
                        out.push(Strokes {
                            name: holes,
                            purpose: Purpose::Hole,
                            shapes: inside,
                        });
                    }
                    out.push(Strokes {
                        name,
                        purpose: Purpose::Outline,
                        shapes: outlines,
                    });
                }
            }
        }
        out
    }
}

impl Layer {
    /// The areas of a drawing, such as a plate. Its holes go on a layer of their own, whose name has
    /// `--holes` at the end. Nobody can choose such a name, so it is never that of another layer
    pub fn areas(name: LayerName, drawing: &Drawing) -> Self {
        let holes = name.for_holes();
        Self::areas_and_holes(name, holes, drawing)
    }

    /// The areas of a drawing with another name for the layer of its holes. The same name puts them
    /// on one layer with the outlines
    pub fn areas_and_holes(name: LayerName, holes: LayerName, drawing: &Drawing) -> Self {
        Self::with_marks(name, holes, drawing, &[])
    }

    /// Closed areas and independent open paths on the same layer
    pub fn with_marks(
        name: LayerName,
        holes: LayerName,
        drawing: &Drawing,
        marks: &[Path],
    ) -> Self {
        let areas = drawing.profiles().iter().map(|p| {
            let (outline, holes) = p.loops().split_first().expect("a profile has an outline");
            Area {
                outline: Shape::of_loop(outline),
                holes: holes.iter().map(Shape::of_loop).collect(),
            }
        });
        let areas = areas.collect();
        Self {
            name,
            content: Content::Areas {
                areas,
                holes,
                marks: marks
                    .iter()
                    .filter(|p| !p.curves().is_empty())
                    .map(|p| Shape::Open(p.merged()))
                    .collect(),
            },
        }
    }

    /// Lines that are no edge of an area, open or closed
    ///
    /// Fails with [`BlueprintError::Empty`] when there are none
    pub fn lines(
        name: LayerName,
        purpose: LinePurpose,
        chains: &[Chain],
    ) -> Result<Self, BlueprintError> {
        // a path that only started draws nothing
        let drawn = chains.iter().filter(|c| !c.curves().is_empty());
        let shapes: Vec<Shape> = drawn
            .map(|c| match c {
                Chain::Closed(l) => Shape::of_loop(l),
                Chain::Open(p) => Shape::of_path(p),
            })
            .collect();
        if shapes.is_empty() {
            return Err(BlueprintError::Empty);
        }
        Ok(Self {
            name,
            content: Content::Lines { shapes, purpose },
        })
    }

    /// Its name, which is that of the outlines when there are holes too
    pub fn name(&self) -> &LayerName {
        &self.name
    }

    /// The name of the layer that only holes are on, if there is one
    fn holes_name(&self) -> Option<&LayerName> {
        match &self.content {
            Content::Areas { areas, holes, .. } => {
                let has_holes = areas.iter().any(|a| !a.holes.is_empty());
                (has_holes && *holes != self.name).then_some(holes)
            }
            Content::Lines { .. } => None,
        }
    }

    /// The pieces of material, or nothing for a layer of lines
    pub(crate) fn material(&self) -> Option<(&[Area], &[Shape])> {
        match &self.content {
            Content::Areas { areas, marks, .. } => Some((areas, marks)),
            Content::Lines { .. } => None,
        }
    }
}

impl Shape {
    fn of_path(p: &Path) -> Self {
        let path = p.merged();
        if let [arc @ Curve::Arc { center, u, .. }] = *path.curves()
            && arc.is_whole_turn()
            && arc.kind() == CurveKind::Circle
        {
            return Self::Circle {
                center,
                radius: u.len(),
            };
        }
        Self::Open(path)
    }

    fn of_loop(l: &Loop) -> Self {
        match l.whole_turn() {
            Some(arc @ Curve::Arc { center, u, .. }) if arc.kind() == CurveKind::Circle => {
                Self::Circle {
                    center,
                    radius: u.len(),
                }
            }
            Some(arc) => Self::Ellipse {
                arc,
                outline: l.merged(),
            },
            None => Self::Closed(l.merged()),
        }
    }

    pub(crate) fn bounds(&self) -> Bounds2 {
        match self {
            Self::Circle { center, radius } => {
                let r = v2(*radius, *radius);
                Bounds2::around(*center - r).with(*center + r)
            }
            Self::Ellipse { outline: l, .. } | Self::Closed(l) => l.bounds(),
            Self::Open(p) => p.bounds(),
        }
    }
}
