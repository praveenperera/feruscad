use color_eyre::{Result, eyre::ensure};
use feruscad_files::{
    Blueprint, DxfOptions, Layer, LinePurpose, SvgLook, SvgScale, read_dxf, read_svg, write_dxf,
    write_svg,
};
use feruscad_kernel::{Chain, CurveKind, Loop, Path, Profile, v2};
use std::f64::consts::PI;

use crate::{export::Format, read::Readback};

pub(crate) fn write(format: Format) -> Result<Vec<u8>> {
    let panel = Profile::with_holes(
        Loop::rectangle(30., 20., Default::default())?,
        vec![Loop::circle(2.)?],
    )?;
    let mut mark = Path::start(v2(-10., 4.))?;
    mark.line_to(v2(-6., 4.))?
        .arc_through(v2(-4., 6.), v2(-2., 4.))?;
    let blueprint = Blueprint::new(
        "panel".parse()?,
        vec![
            Layer::areas("profile".parse()?, &panel.into()),
            Layer::lines("mark".parse()?, LinePurpose::Engrave, &[Chain::Open(mark)])?,
        ],
    )?;
    Ok(match format {
        Format::Svg => write_svg(&blueprint, SvgLook::Cut),
        Format::Dxf => write_dxf(&blueprint),
        _ => unreachable!("solid"),
    }
    .into_bytes())
}

pub(crate) fn check(format: Format, data: &[u8], issues: &mut Vec<String>) -> Result<Readback> {
    let mut curves = Vec::new();
    match format {
        Format::Dxf => {
            let file = read_dxf(data, &DxfOptions::default())?;
            ensure!(
                file.skipped.is_empty() && file.degenerate == 0,
                "dropped DXF entities"
            );
            curves.extend(file.outlines.into_iter().map(|o| (o.layer, o.chain)));
        }
        Format::Svg => {
            let file = read_svg(data, SvgScale::FromFile)?;
            ensure!(file.skipped.is_empty(), "dropped SVG elements");
            for shape in file.shapes {
                let layer = shape.layer.as_deref().unwrap_or_default();
                curves.extend(shape.chains.into_iter().map(|c| (layer.to_owned(), c)));
            }
        }
        _ => unreachable!("solid"),
    }
    let mut layers = Vec::new();
    let mut closed = 0;
    let mut open = 0;
    let mut length_mm = 0.;
    let mut area_mm2 = 0.;
    let mut circles = 0;
    let mut lines = 0;
    let mut arcs = 0;
    let mut spans = Vec::new();
    for (layer, chain) in curves {
        let bounds = match &chain {
            Chain::Closed(l) => {
                closed += 1;
                let area = l.area().abs();
                if (area - 4. * PI).abs() < 1e-5 {
                    circles += 1;
                    area_mm2 -= area;
                    if layer != "profile--holes" {
                        issues.push("hole layer".into());
                    }
                } else {
                    area_mm2 += area;
                    if layer != "profile" {
                        issues.push("outline layer".into());
                    }
                }
                l.bounds()
            }
            Chain::Open(p) => {
                open += 1;
                if layer != "mark" {
                    issues.push("mark layer".into());
                }
                p.bounds()
            }
        };
        spans.push(bounds);
        layers.push(layer);
        for curve in chain.curves() {
            length_mm += curve.length();
            match curve.kind() {
                CurveKind::Line => lines += 1,
                CurveKind::Circle => arcs += 1,
                _ => issues.push("curve type".into()),
            }
        }
    }
    spans.sort_by(|a, b| a.width().total_cmp(&b.width()));
    if let [hole, mark, outline] = spans.as_slice()
        && ((hole.center() - outline.center()).len() > 1e-5
            || (mark.center() - outline.center() - v2(-6., 5.)).len() > 1e-5
            || (outline.width() - 30.).abs() > 1e-5
            || (outline.height() - 20.).abs() > 1e-5)
    {
        issues.push("drawing bounds".into());
    }
    if (closed, open, circles, lines) != (2, 1, 1, 5)
        || arcs < 2
        || (length_mm - 104. - 6. * PI).abs() > 1e-5
        || (area_mm2 - 600. + 4. * PI).abs() > 1e-5
    {
        issues.push("drawing geometry".into());
    }
    layers.sort();
    Ok(Readback::Drawing {
        layers,
        closed,
        open,
        length_mm,
        area_mm2,
    })
}
