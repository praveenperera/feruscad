//! Keep independent chains together on their source layer

use std::collections::BTreeMap;

use crate::plan::readback;
use feruscad_files::{
    Blueprint, DxfOptions, FileUnit, ImportErrorKind, Layer, LayerName, LinePurpose, PartName,
    ScaleSource, SvgLook, SvgScale, drawing_of, read_dxf, read_dxf_entities, read_svg, write_dxf,
    write_svg,
};
use feruscad_kernel::{Bounds2, Chain, FillRule, ShapeErrorKind, limit_now};

use crate::{ExchangeError, Format, Inventory, Item, Model, Origin, Outcome, Refusal, Transfer};

type Layers = BTreeMap<String, Vec<Chain>>;

pub(super) fn svg(
    name: &str,
    bytes: &[u8],
    unit: Option<FileUnit>,
) -> Result<(Inventory, Model), ExchangeError> {
    let scale = unit.map_or(SvgScale::FromFile, |u| {
        SvgScale::Millimeters(u.millimeters())
    });
    let file = read_svg(bytes, scale)?;
    let mut inv = Inventory::new(name, Format::Svg, unit.map(FileUnit::millimeters));
    if file.styled > 0 {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "appearance",
                Outcome::Unsupported,
                "svg_presentation",
            )
            .detail(format!(
                "{} styled elements use the destination appearance",
                file.styled
            )),
        );
    }
    let mut layers = Layers::new();
    for shape in file.shapes {
        let layer = shape.layer.as_deref().unwrap_or("0");
        layers.entry(layer.into()).or_default().extend(shape.chains);
    }
    Ok(finish(inv, layers, file.source, file.skipped))
}

pub(super) fn dxf(
    name: &str,
    bytes: &[u8],
    unit: Option<FileUnit>,
) -> Result<(Inventory, Model), ExchangeError> {
    let file = read_dxf(bytes, &DxfOptions { layer: None, unit })?;
    let mut inv = Inventory::new(name, Format::Dxf, Some(file.scale.millimeters));
    let height = file.outlines[0].height;
    if file.joined > 0 {
        inv.transfers.push(
            Transfer::imported("document", "endpoints", Outcome::Fixed, "endpoints_joined")
                .detail(format!("{} pairs within 0.001 mm", file.joined)),
        );
    }
    if file.degenerate > 0 {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "curves",
                Outcome::Unsupported,
                "degenerate_entity",
            )
            .detail(format!(
                "{} entities below the joining tolerance",
                file.degenerate
            )),
        );
    }
    if height != 0.0 {
        inv.transfers.push(
            Transfer::imported("document", "height", Outcome::Unsupported, "drawing_plane")
                .detail(format!("plane at {height} mm")),
        );
    }
    let mut layers = Layers::new();
    for outline in file.outlines {
        if outline.height != height {
            return Err(Refusal::MultipleHeights.into());
        }
        layers.entry(outline.layer).or_default().push(outline.chain);
    }
    Ok(finish(inv, layers, file.scale.source, file.skipped))
}

fn finish(
    mut inv: Inventory,
    layers: Layers,
    source: ScaleSource,
    skipped: Vec<(String, usize)>,
) -> (Inventory, Model) {
    match source {
        ScaleSource::Assumed => {
            inv.unit = None;
            inv.millimeters_per_unit = None;
            let mut loss =
                Transfer::imported("document", "units", Outcome::Missing, "unspecified_units");
            loss.remedy = Some("Specify the unit of one drawing coordinate");
            inv.transfers.push(loss);
        }
        ScaleSource::Caller => {
            let mut override_unit =
                Transfer::imported("document", "units", Outcome::Translated, "caller_unit");
            override_unit.origin = Origin::Authored;
            inv.transfers.push(override_unit);
        }
        ScaleSource::File => inv.transfers.push(Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        )),
    }
    for (kind, count) in skipped {
        inv.transfers.push(
            Transfer::imported(&kind, "entity", Outcome::Unsupported, "skipped_entity")
                .detail(format!("{count} omitted")),
        );
    }
    inv.definitions.known = layers.len();
    let mut drawing = Vec::with_capacity(layers.len());
    for (name, chains) in layers {
        let id = format!("layer-{}", drawing.len() + 1);
        inv.items.push(Item {
            id,
            name,
            occurrences: Vec::new(),
            missing: None,
        });
        drawing.push(chains);
    }
    (inv, Model::Drawing(drawing))
}

fn layer(name: &str, chains: &[Chain]) -> Result<Layer, Refusal> {
    let name = LayerName::from_file(name).map_err(|_| Refusal::InvalidInput {
        message: format!("unsupported layer name {name}"),
    })?;
    let mut loops = Vec::new();
    let mut marks = Vec::new();
    for chain in chains {
        match chain {
            Chain::Closed(outline) => loops.push(outline.clone()),
            Chain::Open(path) => marks.push(path.clone()),
        }
    }
    // touching paths are valid strokes even when they cannot bound material
    if !loops.is_empty() {
        match drawing_of(&loops, FillRule::EvenOdd) {
            Ok(areas) => return Ok(Layer::with_marks(name.clone(), name, &areas, &marks)),
            Err(ImportErrorKind::Shape(error))
                if let ShapeErrorKind::OverBudget(limit) = error.kind =>
            {
                return Err(limit.into());
            }
            Err(_) => {}
        }
    }
    Layer::lines(name, LinePurpose::Engrave, chains).map_err(|e| Refusal::InvalidInput {
        message: e.to_string(),
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Paths {
    open: usize,
    closed: usize,
}

impl Paths {
    fn add(&mut self, chain: &Chain) {
        match chain {
            Chain::Open(_) => self.open += 1,
            Chain::Closed(_) => self.closed += 1,
        }
    }
}

/// Measure the written strokes before DXF outline reconstruction can move endpoints
#[derive(Debug, Default)]
struct Strokes {
    bounds: Option<Bounds2>,
    length: f64,
}

impl Strokes {
    fn add(&mut self, chain: &Chain) -> Result<(), Refusal> {
        for curve in chain.curves() {
            if let Some(limit) = limit_now() {
                return Err(limit.into());
            }
            let bounds = curve.bounds();
            self.bounds = Some(self.bounds.map_or(bounds, |previous| previous.join(bounds)));
            self.length += curve.length();
        }
        Ok(())
    }

    fn agrees(&self, other: &Self) -> bool {
        // allow for rounded DXF coordinates and numerical integration of split arcs
        const POSITION: f64 = 1e-5;
        let Some((a, b)) = self.bounds.zip(other.bounds) else {
            return false;
        };
        (a.low() - b.low()).len() <= POSITION
            && (a.high() - b.high()).len() <= POSITION
            && (self.length - other.length).abs() <= POSITION + (1e-9 * self.length).min(1e-4)
    }
}

#[derive(Debug)]
enum Output {
    Svg {
        look: SvgLook,
        paths: BTreeMap<String, Paths>,
    },
    Dxf {
        strokes: BTreeMap<String, Strokes>,
    },
}

/// The writer and its layer checks share the names chosen for the output
#[derive(Debug)]
pub(super) struct Drawing {
    print: Blueprint,
    output: Output,
}

impl Drawing {
    pub(super) fn new(
        layers: Vec<(&str, &[Chain])>,
        svg: Option<SvgLook>,
        transfers: &mut Vec<Transfer>,
    ) -> Result<Self, Refusal> {
        let mut output = match svg {
            Some(look) => Output::Svg {
                look,
                paths: BTreeMap::new(),
            },
            None => Output::Dxf {
                strokes: BTreeMap::new(),
            },
        };
        let mut print = Vec::with_capacity(layers.len());
        for (name, chains) in layers {
            let layer = layer(name, chains)?;
            let emitted = layer.name().as_str();
            if emitted != name {
                transfers.push(
                    Transfer::imported(name, "name", Outcome::Translated, "layer_name_normalized")
                        .detail(format!("Output layer is {emitted}")),
                );
            }
            transfers.push(Transfer::imported(
                name,
                "curves",
                Outcome::Translated,
                "vector_paths",
            ));
            match &mut output {
                Output::Svg { paths, .. } => {
                    let counts = paths.entry(emitted.to_owned()).or_default();
                    for chain in chains {
                        counts.add(chain);
                    }
                }
                Output::Dxf { strokes } => {
                    let measures = strokes.entry(emitted.to_owned()).or_default();
                    for chain in chains {
                        measures.add(chain)?;
                    }
                }
            }
            print.push(layer);
        }
        let print =
            Blueprint::new(PartName::default(), print).map_err(|e| Refusal::InvalidInput {
                message: e.to_string(),
            })?;
        Ok(Self { print, output })
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        match self.output {
            Output::Svg { look, .. } => write_svg(&self.print, look),
            Output::Dxf { .. } => write_dxf(&self.print),
        }
        .into_bytes()
    }

    pub(super) fn check(&self, bytes: &[u8]) -> Result<Vec<Transfer>, Refusal> {
        match &self.output {
            Output::Svg { paths, .. } => {
                let file = read_svg(bytes, SvgScale::FromFile).map_err(readback)?;
                let mut found = BTreeMap::<&str, Paths>::new();
                for shape in &file.shapes {
                    let name = shape
                        .layer
                        .as_deref()
                        .ok_or_else(|| readback("missing SVG layer"))?;
                    for chain in &shape.chains {
                        found.entry(name).or_default().add(chain);
                    }
                }
                if file.source != ScaleSource::File
                    || !file.skipped.is_empty()
                    || paths.len() != found.len()
                    || paths
                        .iter()
                        .any(|(name, p)| found.get(name.as_str()) != Some(p))
                {
                    return Err(readback("SVG scale, layers or paths changed"));
                }
                Ok(Vec::new())
            }
            Output::Dxf { strokes } => check_dxf(bytes, strokes),
        }
    }
}

fn check_dxf(bytes: &[u8], expected: &BTreeMap<String, Strokes>) -> Result<Vec<Transfer>, Refusal> {
    let file = read_dxf_entities(bytes, &DxfOptions::default()).map_err(readback)?;
    if file.scale.source != ScaleSource::File
        || file.scale.millimeters != 1.0
        || !file.skipped.is_empty()
        || file.degenerate != 0
    {
        return Err(readback("DXF scale changed or entities were lost"));
    }
    let mut found = BTreeMap::<&str, Strokes>::new();
    let mut short = BTreeMap::<&str, usize>::new();
    for entity in &file.outlines {
        found.entry(&entity.layer).or_default().add(&entity.chain)?;
        if entity.below_join_tolerance() {
            *short.entry(&entity.layer).or_default() += 1;
        }
    }
    if expected.len() != found.len()
        || expected.iter().any(|(name, strokes)| {
            found
                .get(name.as_str())
                .is_none_or(|actual| !strokes.agrees(actual))
        })
    {
        return Err(readback("DXF layer, bounds or stroke length changed"));
    }
    Ok(short
        .into_iter()
        .map(|(name, count)| {
            Transfer::imported(name, "curves", Outcome::Preserved, "dxf_short_entity")
                .detail(format!(
                    "Joining DXF outlines within 0.001 mm omits {count} short entities in this layer"
                ))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxf_readback_rejects_lost_layers_strokes_and_changed_geometry() {
        let svg = |paths: &str| {
            let text = format!(r#"<svg width="20mm" viewBox="0 0 20 20">{paths}</svg>"#);
            read_svg(text.as_bytes(), SvgScale::FromFile).unwrap()
        };
        let original = svg(r#"<path d="M0 0H10 M0 5H10 M0 10H10"/><line x2="3"/>"#);
        let make = |first: &[Chain], second: bool| {
            let mut layers = vec![("plate", first)];
            if second {
                layers.push(("marks", original.shapes[1].chains.as_slice()));
            }
            Drawing::new(layers, None, &mut Vec::new()).unwrap()
        };
        let strokes = &original.shapes[0].chains;
        let expected = make(strokes, true);
        assert_eq!(expected.check(&expected.encode()).unwrap().len(), 0);
        assert!(expected.check(&make(strokes, false).encode()).is_err());
        let missing = [strokes[0].clone(), strokes[2].clone()];
        assert!(expected.check(&make(&missing, true).encode()).is_err());
        for paths in [
            r#"<path d="M0 0H10 M0 5H7 M0 10H10"/>"#,
            r#"<path d="M0 0H10 M0 5H10 M0 12H10"/>"#,
        ] {
            let changed = svg(paths);
            assert!(
                expected
                    .check(&make(&changed.shapes[0].chains, true).encode())
                    .is_err()
            );
        }
    }
}
