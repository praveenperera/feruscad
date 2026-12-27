//! Keep independent chains together on their source layer

use std::collections::{BTreeMap, BTreeSet};

use crate::plan::readback;
use feruscad_files::{
    Blueprint, DxfOptions, FileUnit, ImportErrorKind, Layer, LayerName, LinePurpose, PartName,
    ScaleSource, SvgLook, SvgScale, drawing_of, read_dxf, read_dxf_entities, read_svg, write_dxf,
    write_svg,
};
use feruscad_kernel::{Bounds2, Chain, Curve, FillRule, ShapeErrorKind, V2, limit_now, v2};

use crate::{ExchangeError, Format, Inventory, Item, Model, Origin, Outcome, Refusal, Transfer};

type Layers = BTreeMap<String, Vec<Chain>>;

/// The output name is assigned before selection so a subset keeps the same labels
#[derive(Debug)]
pub(crate) struct SourceLayer {
    id: String,
    name: LayerName,
    chains: Vec<Chain>,
}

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
    let file = read_dxf(
        bytes,
        &DxfOptions {
            layer: None,
            unit,
            keep_layers: true,
        },
    )?;
    let mut inv = Inventory::new(name, Format::Dxf, Some(file.scale.millimeters));
    let height = file.plane_height().ok_or(Refusal::MultipleHeights)?;
    let style = file.presentation;
    for (count, property, reason, effect) in [
        (
            style.unreadable,
            "appearance",
            "dxf_unreadable_presentation",
            "unreadable display attributes were ignored",
        ),
        (
            style.colors,
            "appearance",
            "dxf_color",
            "color settings use the destination colors",
        ),
        (
            style.linetypes,
            "appearance",
            "dxf_linetype",
            "linetype settings use the destination line pattern",
        ),
        (
            style.lineweights,
            "appearance",
            "dxf_lineweight",
            "lineweight settings use the destination stroke width",
        ),
        (
            style.off,
            "visibility",
            "dxf_layer_off",
            "off layers can become visible",
        ),
        (
            style.frozen,
            "visibility",
            "dxf_layer_frozen",
            "frozen layers can become visible",
        ),
    ] {
        if count > 0 {
            inv.transfers.push(
                Transfer::imported("document", property, Outcome::Unsupported, reason)
                    .detail(format!("{count} {effect}")),
            );
        }
    }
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
    // reserve all source names, including names that look like generated IDs
    let mut reserved: BTreeSet<_> = layers.keys().map(|s| s.to_lowercase()).collect();
    let mut seen = BTreeSet::new();
    for (name, chains) in layers {
        let id = format!("layer-{}", drawing.len() + 1);
        inv.items.push(Item {
            id: id.clone(),
            name: name.clone(),
            occurrences: Vec::new(),
            missing: None,
        });
        let (candidate, reason) = match LayerName::from_file(&name) {
            Ok(label) if seen.insert(label.as_str().to_lowercase()) => {
                (Some(label), "layer_name_normalized")
            }
            Ok(_) => (None, "layer_name_disambiguated"),
            Err(_) => {
                let sanitized = LayerName::from_label(&name)
                    .ok()
                    .filter(|label| reserved.insert(label.as_str().to_lowercase()));
                (sanitized, "layer_renamed")
            }
        };
        let output = candidate.unwrap_or_else(|| {
            let mut alias = id.clone();
            let mut suffix = 1;
            while !reserved.insert(alias.clone()) {
                alias = format!("{id}-{suffix}");
                suffix += 1;
            }
            alias.parse().expect("a generated layer ID is a valid name")
        });
        if output.as_str() != name {
            inv.transfers.push(
                Transfer::imported(&id, "name", Outcome::Translated, reason)
                    .detail(format!("Layer {name} is written as {output}")),
            );
        }
        drawing.push(SourceLayer {
            id,
            name: output,
            chains,
        });
    }
    (inv, Model::Drawing(drawing))
}

fn layer(name: LayerName, chains: &[Chain]) -> Result<Layer, Refusal> {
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

/// Geometry independent of whether the reader closes a path at a shared corner
#[derive(Debug, Default)]
struct Strokes {
    paths: usize,
    svg_rounding: f64,
    bounds: Option<Bounds2>,
    length: f64,
}

impl Strokes {
    fn add(&mut self, chain: &Chain) -> Result<(), Refusal> {
        self.paths += 1;
        for curve in chain.curves() {
            if let Some(limit) = limit_now() {
                return Err(limit.into());
            }
            let bounds = curve.bounds();
            self.bounds = Some(self.bounds.map_or(bounds, |previous| previous.join(bounds)));
            self.length += curve.length();
            // a radius rounded by half a millionth changes length in proportion to sweep
            // straight segments and the three legs of a cubic also round both endpoints
            self.svg_rounding += match curve {
                Curve::Arc { sweep, .. } => {
                    let ends = if curve.is_whole_turn() { 0.0 } else { 2e-6 };
                    sweep.abs() * 5e-7 + ends
                }
                Curve::Line { .. } => 2e-6,
                Curve::Bezier { .. } => 6e-6,
            };
        }
        Ok(())
    }

    fn agrees(&self, other: &Self, origin: V2, svg: bool) -> bool {
        // SVG rounds each coordinate to six decimals and DXF can split arcs
        const POSITION: f64 = 1e-5;
        let Some((a, b)) = self.bounds.zip(other.bounds) else {
            return false;
        };
        let rounding = if svg { self.svg_rounding } else { 0. };
        (!svg || self.paths == other.paths)
            && (a.low() - origin - b.low()).len() <= POSITION
            && (a.high() - origin - b.high()).len() <= POSITION
            && (self.length - other.length).abs()
                <= POSITION + rounding + (1e-9 * self.length).min(1e-4)
    }
}

#[derive(Debug)]
struct Expected {
    id: String,
    strokes: Strokes,
}

/// The writer and its layer checks share the names chosen for the output
#[derive(Debug)]
pub(super) struct Drawing {
    print: Blueprint,
    svg: Option<SvgLook>,
    expected: BTreeMap<String, Expected>,
}

impl Drawing {
    pub(super) fn new(
        layers: Vec<&SourceLayer>,
        svg: Option<SvgLook>,
        transfers: &mut Vec<Transfer>,
    ) -> Result<Self, Refusal> {
        let mut expected = BTreeMap::new();
        let mut print = Vec::with_capacity(layers.len());
        for SourceLayer { id, name, chains } in layers {
            let layer = layer(name.clone(), chains)?;
            let emitted = layer.name().as_str();
            transfers.push(
                Transfer::imported(id, "curves", Outcome::Translated, "vector_paths")
                    .detail(format!("Output layer is {emitted}")),
            );
            let mut strokes = Strokes::default();
            for chain in chains {
                strokes.add(chain)?;
            }
            expected.insert(
                emitted.to_owned(),
                Expected {
                    id: id.clone(),
                    strokes,
                },
            );
            print.push(layer);
        }
        let print =
            Blueprint::new(PartName::default(), print).map_err(|e| Refusal::InvalidInput {
                message: e.to_string(),
            })?;
        Ok(Self {
            print,
            svg,
            expected,
        })
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        match self.svg {
            Some(look) => write_svg(&self.print, look),
            None => write_dxf(&self.print),
        }
        .into_bytes()
    }

    pub(super) fn check(&self, bytes: &[u8]) -> Result<Vec<Transfer>, Refusal> {
        if let Some(look) = self.svg {
            let file = read_svg(bytes, SvgScale::FromFile).map_err(readback)?;
            if file.source != ScaleSource::File || !file.skipped.is_empty() {
                return Err(readback("SVG scale changed or elements were lost"));
            }
            let mut found = BTreeMap::<&str, Strokes>::new();
            for shape in &file.shapes {
                let name = shape
                    .layer
                    .as_deref()
                    .ok_or_else(|| readback("missing SVG layer"))?;
                for chain in &shape.chains {
                    found.entry(name).or_default().add(chain)?;
                }
            }
            self.check_strokes(&found, look.page_origin(self.print.bounds()))?;
            return Ok(Vec::new());
        }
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
        self.check_strokes(&found, v2(0., 0.))?;
        Ok(short.into_iter().map(|(name, count)| {
            Transfer::imported(&self.expected[name].id, "curves", Outcome::Preserved, "dxf_short_entity")
                .detail(format!(
                    "Joining DXF outlines within 0.001 mm omits {count} short entities on layer {name}"
                ))
        }).collect())
    }

    fn check_strokes(&self, found: &BTreeMap<&str, Strokes>, origin: V2) -> Result<(), Refusal> {
        if self.expected.len() != found.len()
            || self.expected.iter().any(|(name, expected)| {
                found.get(name.as_str()).is_none_or(|actual| {
                    !expected.strokes.agrees(actual, origin, self.svg.is_some())
                })
            })
        {
            return Err(readback("Drawing layer, bounds or stroke length changed"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_rounding_does_not_hide_an_enlarged_inner_hole() {
        let input = br#"<svg width="30mm" viewBox="0 0 30 30">
            <circle cx="15" cy="15" r="10"/>
            <circle cx="15" cy="15" r="1.7859375"/></svg>"#;
        let file = read_svg(input, SvgScale::FromFile).unwrap();
        let plate = SourceLayer {
            id: "layer-1".into(),
            name: "plate".parse().unwrap(),
            chains: file
                .shapes
                .into_iter()
                .flat_map(|shape| shape.chains)
                .collect(),
        };
        let drawing = Drawing::new(vec![&plate], Some(SvgLook::Cut), &mut Vec::new()).unwrap();
        let bytes = drawing.encode();
        drawing.check(&bytes).unwrap();
        let changed = String::from_utf8(bytes)
            .unwrap()
            .replace(r#"r="1.785938""#, r#"r="1.795938""#);
        assert!(changed.contains(r#"r="1.795938""#));
        assert!(matches!(
            drawing.check(changed.as_bytes()),
            Err(Refusal::ReadbackFailed { .. })
        ));
    }

    #[test]
    fn drawing_readback_rejects_lost_layers_strokes_and_changed_geometry() {
        let svg = |paths: &str| {
            let text = format!(r#"<svg width="20mm" viewBox="0 0 20 20">{paths}</svg>"#);
            read_svg(text.as_bytes(), SvgScale::FromFile).unwrap()
        };
        let original = svg(r#"<path d="M0 0H10 M0 5H10 M0 10H10"/><line x2="3"/>"#);
        for target in [None, Some(SvgLook::Picture), Some(SvgLook::Cut)] {
            let make = |first: &[Chain], second: bool| {
                let plate = SourceLayer {
                    id: "layer-1".into(),
                    name: "plate".parse().unwrap(),
                    chains: first.to_vec(),
                };
                let marks = SourceLayer {
                    id: "layer-2".into(),
                    name: "marks".parse().unwrap(),
                    chains: original.shapes[1].chains.clone(),
                };
                let mut layers = vec![&plate];
                if second {
                    layers.push(&marks);
                }
                Drawing::new(layers, target, &mut Vec::new()).unwrap()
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
}
