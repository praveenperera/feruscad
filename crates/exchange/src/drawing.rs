//! Keep independent chains together on their source layer

use std::collections::BTreeMap;

use crate::plan::readback;
use feruscad_files::{
    Blueprint, DxfOptions, FileUnit, Layer, LayerName, LinePurpose, PartName, ScaleSource, SvgLook,
    SvgScale, drawing_of, read_dxf, read_svg, write_dxf, write_svg,
};
use feruscad_kernel::{Chain, FillRule};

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
    if !loops.is_empty()
        && let Ok(areas) = drawing_of(&loops, FillRule::EvenOdd)
    {
        return Ok(Layer::with_marks(name.clone(), name, &areas, &marks));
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

/// The writer and expected path topology on each layer
#[derive(Debug)]
pub(super) struct Drawing<'a> {
    print: Blueprint,
    expected: BTreeMap<&'a str, Paths>,
    svg: Option<SvgLook>,
}

impl<'a> Drawing<'a> {
    pub(super) fn new(
        layers: Vec<(&'a str, &[Chain])>,
        svg: Option<SvgLook>,
    ) -> Result<Self, Refusal> {
        let mut expected = BTreeMap::new();
        let mut print = Vec::with_capacity(layers.len());
        for (name, chains) in layers {
            print.push(layer(name, chains)?);
            let mut paths = Paths::default();
            for chain in chains {
                paths.add(chain);
            }
            expected.insert(name, paths);
        }
        let print =
            Blueprint::new(PartName::default(), print).map_err(|e| Refusal::InvalidInput {
                message: e.to_string(),
            })?;
        Ok(Self {
            print,
            expected,
            svg,
        })
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        match self.svg {
            Some(look) => write_svg(&self.print, look),
            None => write_dxf(&self.print),
        }
        .into_bytes()
    }

    pub(super) fn check(&self, bytes: &[u8]) -> Result<bool, Refusal> {
        let mut found = BTreeMap::<&str, Paths>::new();
        if self.svg.is_some() {
            let file = read_svg(bytes, SvgScale::FromFile).map_err(readback)?;
            for shape in &file.shapes {
                let name = shape
                    .layer
                    .as_deref()
                    .ok_or_else(|| readback("missing SVG layer"))?;
                for chain in &shape.chains {
                    found.entry(name).or_default().add(chain);
                }
            }
            Ok(file.source == ScaleSource::File
                && file.skipped.is_empty()
                && found == self.expected)
        } else {
            let file = read_dxf(bytes, &DxfOptions::default()).map_err(readback)?;
            for outline in &file.outlines {
                found.entry(&outline.layer).or_default().add(&outline.chain);
            }
            Ok(file.scale.source == ScaleSource::File
                && file.scale.millimeters == 1.0
                && file.skipped.is_empty()
                && file.degenerate == 0
                && found == self.expected)
        }
    }
}
