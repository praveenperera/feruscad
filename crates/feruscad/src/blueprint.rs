//! Flat drawings for laser cutters, routers and drawing programs, as DXF and SVG files

use feruscad_files::{self as files, LayerName, LayerNameError, LinePurpose, PartName, SvgLook};
use feruscad_kernel::{self as kernel, Chain};

use crate::drawing::Drawing;
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::import::name_of;
use crate::path::Path;
use crate::place::Plane;
use crate::solid::Solid;

/// A flat drawing in named layers, in millimeters
///
/// [`dxf`](Self::dxf) and [`svg`](Self::svg) make the files. Circles, arcs, ellipses and Beziers
/// stay what they are in both, so a laser cutter gets a round hole and not a row of short lines
///
/// ```
/// use feruscad::{Blueprint, Drawing, Loop, SvgLook, mm};
///
/// # fn main() -> feruscad::Result<()> {
/// let outline = Loop::rounded_rectangle(mm(80.0), mm(50.0), mm(6.0))?;
/// let hole = Loop::circle(mm(8.0))?;
/// let plate = Drawing::from(outline).with_holes(&[hole.into()])?;
/// let print = Blueprint::new("front plate")?.with("plate", &plate)?;
/// // the hole is a circle on a layer of its own
/// assert!(print.dxf()?.contains("\nCIRCLE\n"));
/// let svg = print.svg(SvgLook::Cut)?;
/// assert!(svg.contains("width=\"80mm\" height=\"50mm\""));
/// assert!(svg.contains("<g id=\"plate--holes\""));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Blueprint {
    title: PartName,
    layers: Vec<files::Layer>,
    faceted: usize,
}

/// A solid seen flat, with the true curves of its outlines
///
/// [`Solid::projection`] and [`Solid::cross_section`] give it
#[derive(Clone, Debug, PartialEq)]
pub struct FlatView {
    drawing: Drawing,
    faceted: usize,
}

impl FlatView {
    fn of(made: kernel::ExactSheet) -> Self {
        Self {
            drawing: made.sheet.drawing().clone().into(),
            faceted: made.faceted,
        }
    }

    /// The areas with their holes
    pub fn drawing(&self) -> &Drawing {
        &self.drawing
    }

    /// How many curved pieces of the outlines are rows of short lines, as fine as the tolerance of
    /// the solid. This includes sloped cut rims that project to noncircular curves
    pub fn faceted_curve_count(&self) -> usize {
        self.faceted
    }
}

impl Solid {
    /// The outline as [`shadow`](Self::shadow) gives it, with circles, arcs and ellipses instead of
    /// the facets of the solid
    ///
    /// This is the drawing to cut a flat part from sheet material. For a pocket that has to take the
    /// printed part, `shadow` follows its real surface
    ///
    /// ```
    /// use feruscad::{Plane, Point3, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let rod = Solid::cylinder(mm(3.0), mm(20.0), Point3::ORIGIN)?;
    /// let seen = rod.projection(Plane::ground())?;
    /// // four quarters of a true circle
    /// assert!((seen.drawing().area().in_mm2() - 9.0 * std::f64::consts::PI).abs() < 1e-9);
    /// assert_eq!(seen.faceted_curve_count(), 0);
    /// # Ok(())
    /// # }
    /// ```
    pub fn projection(&self, plane: Plane) -> Result<FlatView> {
        let made = self.0.exact_shadow(plane.0).step("projection")?;
        Ok(FlatView::of(made))
    }

    /// What a plane cuts, seen from the side that it faces, or nothing where it misses the solid
    ///
    /// Circles, arcs and ellipses are exact where the plane cuts a cylinder, a cone, a ball or a
    /// ring in one. A plane along a flat face shows what lies right behind that face
    pub fn cross_section(&self, plane: Plane) -> Result<Option<FlatView>> {
        let made = self.0.exact_section(plane.0).step("cross section")?;
        Ok(made.map(FlatView::of))
    }
}

/// A name for both files
fn layer_name(name: &str) -> Result<LayerName> {
    name.parse().map_err(|e: LayerNameError| {
        Fault::new(FaultCode::BadName, format!("layer {name:?}"), e.to_string())
            .hint("use a name such as \"cut\" or \"left-door\"")
    })
}

impl Blueprint {
    /// A drawing with nothing on it yet. The title stands in both files, but nobody cuts it
    pub fn new(title: &str) -> Result<Self> {
        Ok(Self {
            title: name_of(title)?,
            layers: Vec::new(),
            faceted: 0,
        })
    }

    /// Adds material with its holes. The holes go on a layer of their own, whose name has `--holes`
    /// at the end, so a machine can cut them first
    ///
    /// The name has letters, digits, `-`, `_` and `.`, and does not end in `--holes` itself. So the
    /// holes of `plate` never share a layer with one that is called `plate-holes`
    pub fn with(mut self, layer: &str, drawing: &Drawing) -> Result<Self> {
        let layer = files::Layer::areas(layer_name(layer)?, &drawing.0);
        self.layers.push(layer);
        Ok(self)
    }

    /// The same with another name for the layer of the holes. The name of the layer itself puts them
    /// together
    pub fn with_holes_on(mut self, layer: &str, holes: &str, drawing: &Drawing) -> Result<Self> {
        let names = (layer_name(layer)?, layer_name(holes)?);
        let layer = files::Layer::areas_and_holes(names.0, names.1, &drawing.0);
        self.layers.push(layer);
        Ok(self)
    }

    /// Adds a flat view of a solid like [`with`](Self::with), and counts the curves that are short
    /// lines in it
    pub fn with_view(self, layer: &str, view: &FlatView) -> Result<Self> {
        let mut all = self.with(layer, &view.drawing)?;
        all.faceted += view.faceted;
        Ok(all)
    }

    /// Adds paths such as marks or folds. A path that goes once around a circle gives a circle
    /// in both files
    pub fn with_paths(self, layer: &str, purpose: LinePurpose, paths: &[Path]) -> Result<Self> {
        let chains = paths.iter().map(|p| Chain::Open(p.0.clone()));
        self.with_chains(layer, purpose, &chains.collect::<Vec<_>>())
    }

    /// Adds the outlines of a drawing as lines, such as letters to engrave. Nothing is cut out
    /// there
    pub fn with_outlines(
        self,
        layer: &str,
        purpose: LinePurpose,
        drawing: &Drawing,
    ) -> Result<Self> {
        let chains = drawing.0.loops().map(|l| Chain::Closed(l.clone()));
        self.with_chains(layer, purpose, &chains.collect::<Vec<_>>())
    }

    fn with_chains(mut self, layer: &str, purpose: LinePurpose, chains: &[Chain]) -> Result<Self> {
        let made = files::Layer::lines(layer_name(layer)?, purpose, chains);
        self.layers.push(made.map_err(|e| {
            let fault = Fault::new(
                FaultCode::NothingLeft,
                format!("layer {layer}"),
                e.to_string(),
            );
            fault.hint("add a path with at least one line or curve")
        })?);
        Ok(self)
    }

    /// The drawing as the text of a DXF file for AutoCAD 2000 and everything after it
    ///
    /// The unit is in the file. Coordinates are those of the drawing. Outlines of lines and arcs are
    /// closed polylines, and holes come before the outline around them. Fails without a layer, and
    /// when two layers have one name
    pub fn dxf(&self) -> Result<String> {
        Ok(files::write_dxf(&self.checked("DXF file")?))
    }

    /// The drawing as the text of an SVG file in its real size
    ///
    /// The page is as large as the drawing. Fails like [`dxf`](Self::dxf)
    pub fn svg(&self, look: SvgLook) -> Result<String> {
        Ok(files::write_svg(&self.checked("SVG file")?, look))
    }

    /// The names of the layers in order, without those of the holes
    pub fn layer_names(&self) -> impl Iterator<Item = &str> {
        self.layers.iter().map(|l| l.name().as_str())
    }

    /// How many curved pieces of its views are rows of short lines, as
    /// [`FlatView::faceted_curve_count`] says
    pub fn faceted_curve_count(&self) -> usize {
        self.faceted
    }

    fn checked(&self, format: &str) -> Result<files::Blueprint> {
        files::Blueprint::new(self.title.clone(), self.layers.clone()).map_err(|e| {
            let subject = format!("{format} {}", self.title);
            let (code, hint) = match e {
                files::BlueprintError::Empty => {
                    (FaultCode::NothingLeft, "add at least one drawing")
                }
                files::BlueprintError::NameTaken(_) => {
                    (FaultCode::NameTaken, "give every layer a name of its own")
                }
            };
            Fault::new(code, subject, e.to_string()).hint(hint)
        })
    }
}
