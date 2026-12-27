use color_eyre::{Result, eyre::ensure};
use feruscad_exchange::{Exchange, Inputs, Limits, Policy, Selection, SvgLook, Target};
use serde::{Deserialize, Serialize};

use crate::export::Format;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Preserved,
    Translated,
    Approximated,
    Fixed,
    Unsupported,
    Missing,
    Invalidated,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Evidence {
    item: String,
    property: String,
    origin: String,
    outcome: Outcome,
    reason: String,
    consequence: Option<String>,
}

pub(crate) fn audit_readback(format: Format, transfers: &[Evidence], issues: &mut Vec<String>) {
    let mut losses = Vec::new();
    for issue in issues.iter() {
        let property = match issue.as_str() {
            "color" | "name" => issue,
            "placement" => "assembly",
            "drawing bounds" | "drawing geometry" | "curve type" => "curves",
            "hole layer" | "outline layer" | "mark layer" => "name",
            "topology" => "surface_geometry",
            _ => continue,
        };
        if !transfers.iter().any(|t| {
            t.property == property
                && matches!(
                    t.outcome,
                    Outcome::Unsupported | Outcome::Missing | Outcome::Invalidated
                )
        }) {
            losses.push(format!("silent:{issue}"));
        }
    }
    for transfer in transfers {
        if transfer.outcome == Outcome::Unsupported
            && matches!(transfer.property.as_str(), "color" | "name")
            && !issues.contains(&transfer.property)
            && format != Format::Stl
        {
            losses.push(format!("false loss:{}", transfer.property));
        }
    }
    issues.extend(losses);
}

pub(crate) fn convert(
    name: &str,
    source: &[u8],
    format: Format,
    painted: bool,
    issues: &mut Vec<String>,
    transfers: &mut Vec<Evidence>,
) -> Result<Vec<u8>> {
    let target = match format {
        Format::Glb => Target::Glb,
        Format::Stl => Target::StlBinary,
        Format::Dxf => Target::Dxf,
        Format::Svg => Target::Svg(SvgLook::Cut),
        _ => unreachable!("unsupported exchange target"),
    };
    let session = Exchange::open(Inputs::new(name, source), Limits::default())?;
    let selected = session.select(Selection::Whole)?;
    let plan = session.plan(selected, target, Policy::AllowRepairs)?;
    let mut bytes = Vec::new();
    let result = plan.execute(&mut bytes, |_| {})?;
    let report = result.report();
    let json = serde_json::to_value(report)?;
    ensure!(
        json["schema"] == "feruscad.exchange"
            && json["version"] == 1
            && json["status"] == "written"
            && json["checks"]["output_readback"] == "passed"
            && json["checks"]["design_requirements"] == "not_run"
            && json["artifact"]["bytes"] == bytes.len()
            && report.excluded().is_empty(),
        "inconsistent exchange report"
    );
    *transfers = serde_json::from_value(json["transfers"].clone())?;
    let mut require = |item: &str, property: &str, expected: Outcome| {
        if !transfers.iter().any(|t| {
            t.item == item
                && t.property == property
                && (t.outcome == expected
                    || (expected == Outcome::Preserved && t.outcome == Outcome::Unsupported))
                && !t.reason.is_empty()
        }) {
            issues.push(format!("silent:{item}/{property}"));
        }
    };
    require(
        "document",
        "units",
        if format == Format::Stl {
            Outcome::Unsupported
        } else {
            Outcome::Translated
        },
    );
    if matches!(format, Format::Dxf | Format::Svg) {
        require("document", "appearance", Outcome::Unsupported);
        require("document", "coordinates", Outcome::Translated);
        for layer in &session.inspect().items {
            require(&layer.id, "curves", Outcome::Translated);
        }
    } else {
        require("document", "assembly", Outcome::Translated);
        if format == Format::Glb {
            require("document", "axes", Outcome::Translated);
        }
        for item in &session.inspect().items {
            require(&item.id, "surface_geometry", Outcome::Approximated);
            let expected = if format == Format::Stl {
                Outcome::Unsupported
            } else {
                Outcome::Preserved
            };
            require(&item.id, "name", expected);
            if painted {
                require(&item.id, "color", expected);
            }
        }
    }
    Ok(bytes)
}
