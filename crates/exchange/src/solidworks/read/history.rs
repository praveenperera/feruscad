//! Read-only search records, separate from model reconstruction

use super::{
    storage::{Allowance, FEATURES, KEYWORDS, Storage, TREE},
    xml,
};
use crate::{Inventory, Outcome, Refusal, Transfer};
use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::check_budget;
use serde::Serialize;

/// Read-only entries in one saved SOLIDWORKS document
#[derive(Debug, Serialize)]
pub struct SolidworksHistory {
    /// Supplied basename
    pub document: String,
    /// Name recorded for the active configuration
    pub configuration: Option<String>,
    /// Named features and sketches in search index order
    pub features: Vec<SolidworksFeature>,
    /// Quoted assignments in the configuration archive, without evaluation
    pub equations: Vec<String>,
}

/// One named feature in the document index
#[derive(Debug, Serialize)]
pub struct SolidworksFeature {
    /// Display name
    pub name: String,
    /// Source type or index tag
    pub kind: String,
    /// Dimension labels and display values
    pub dimensions: Vec<SolidworksDimension>,
}

/// A search entry with the original display units, if present
#[derive(Debug, Serialize)]
pub struct SolidworksDimension {
    /// Source dimension label
    pub name: String,
    /// Uninterpreted display text
    pub value: String,
}

fn keywords(nodes: &[xml::Element<'_>]) -> Result<Vec<SolidworksFeature>> {
    let mut features: Vec<SolidworksFeature> = vec![];
    let mut owner = None;
    for (i, node) in nodes.iter().enumerate().skip(1) {
        if node.tag == "Dimension" {
            ensure!(
                node.parent == owner && !node.text.is_empty(),
                "orphan dimension"
            );
            features
                .last_mut()
                .ok_or_eyre("missing feature")?
                .dimensions
                .push(SolidworksDimension {
                    name: node.require("Name")?.into(),
                    value: node.text.clone(),
                });
        } else if node.parent == Some(0) {
            owner = None;
            if node.tag != "Configuration"
                && let Some(name) = node.get("Name").filter(|v| !v.is_empty())
            {
                features.push(SolidworksFeature {
                    name: name.into(),
                    kind: node.get("Type").unwrap_or(node.tag).into(),
                    dimensions: vec![],
                });
                owner = Some(i);
            }
        }
    }
    Ok(features)
}

fn equations(data: &[u8]) -> Result<Vec<String>> {
    let mut entries = Vec::new();
    for (at, marker) in data.windows(6).enumerate() {
        if at.is_multiple_of(16384) {
            check_budget()?;
        }
        if marker[..3] != [255, 254, 255] || marker[4..] != [b'"', 0] || marker[3] == 255 {
            continue;
        }
        let Some(bytes) = data[at + 4..].get(..2 * usize::from(marker[3])) else {
            continue;
        };
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes);
        if let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>()
            && let Some((name, value)) = text.split_once('=')
            && name.trim().ends_with('"')
            && !value.trim().is_empty()
            && !text.chars().any(char::is_control)
        {
            ensure!(entries.len() < 16384, "too many equation entries");
            entries.push(text);
        }
    }
    Ok(entries)
}

fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.downcast_ref::<Refusal>().is_some() => Err(error),
        Err(_) => {
            check_budget()?;
            Ok(None)
        }
    }
}

#[derive(Default)]
pub(super) struct Configuration {
    pub id: Option<u32>,
    pub name: Option<String>,
    pub assembly: bool,
}

fn configuration(nodes: &[xml::Element<'_>]) -> Result<Configuration> {
    let mut active = None;
    for node in nodes {
        if node.tag == "swConfiguration" && node.flag("swMostRecentConfiguration")? {
            ensure!(
                active.replace(node).is_none(),
                "ambiguous active configuration"
            );
        }
    }
    Ok(Configuration {
        id: active
            .and_then(|node| node.get("swID"))
            .map(str::parse)
            .transpose()?,
        name: active
            .and_then(|node| node.get("swName"))
            .map(str::to_owned),
        assembly: nodes
            .iter()
            .any(|node| node.tag == "swFile" && node.get("swDocType") == Some("ASSEMBLY")),
    })
}

// the XML limits bound one optional index. Stream charges and cancellation
// still apply even if the index itself cannot be read
fn index<'a>(
    bytes: Option<&'a [u8]>,
    root: &str,
    assembly: bool,
) -> Result<Option<Vec<xml::Element<'a>>>> {
    let Some(bytes) = bytes else { return Ok(None) };
    let Ok(nodes) = xml::parse(bytes, root) else {
        check_budget()?;
        return Ok(None);
    };
    if assembly {
        for node in &nodes {
            for label in [Some(node.tag), node.get("Type"), node.get("swType")]
                .into_iter()
                .flatten()
            {
                let lower = label.to_ascii_lowercase();
                ensure!(
                    ![
                        "cut",
                        "weld",
                        "hole",
                        "extrusion",
                        "extrude",
                        "boss",
                        "cavity",
                        "fillet",
                        "chamfer",
                        "revolution",
                        "revolve",
                        "sweep",
                        "mirror",
                        "shell",
                        "combine"
                    ]
                    .iter()
                    .any(|kind| lower.contains(kind)),
                    "assembly-level {label} feature"
                );
            }
        }
    }
    Ok(Some(nodes))
}

pub(super) fn inspect(
    file: &mut Storage<'_>,
    label: &str,
    allowance: &mut Allowance,
    inv: &mut Inventory,
) -> Result<Configuration> {
    let assembly = file.has(TREE);
    let data = optional(file.read(FEATURES, allowance))?;
    let nodes = index(data.as_deref(), "swSolidWorks", assembly)?;
    let nodes = nodes.as_deref().unwrap_or_default();
    let config = optional(configuration(nodes))?.unwrap_or_default();
    let mut incomplete = config.name.is_none();
    let mut features = Vec::new();
    for node in nodes
        .iter()
        .filter(|n| matches!(n.tag, "swFeature" | "swExtFeature"))
    {
        let Some(name) = node.get("swName").filter(|s| !s.trim().is_empty()) else {
            incomplete = true;
            continue;
        };
        features.push(SolidworksFeature {
            name: name.into(),
            kind: node.get("swType").unwrap_or(node.tag).into(),
            dimensions: vec![],
        });
    }
    let data = optional(file.read(KEYWORDS, allowance))?;
    let keywords = index(data.as_deref(), "Keywords", assembly)?
        .map(|nodes| keywords(&nodes))
        .transpose();
    if let Some(entries) = optional(keywords)?.flatten() {
        features.extend(entries);
    } else {
        incomplete = true;
    }
    if incomplete {
        let reason = if !file.has(FEATURES) && !file.has(KEYWORDS) {
            "solidworks_inventory_unavailable"
        } else {
            "solidworks_inventory_incomplete"
        };
        inv.transfers.push(
            Transfer::imported(label, "history", Outcome::Missing, reason)
                .detail("The saved feature or configuration index is absent or unreadable."),
        );
    }
    if config.name.is_some() || !features.is_empty() {
        inv.solidworks_history.push(SolidworksHistory {
            document: label.into(),
            configuration: config.name.clone(),
            features,
            equations: vec![],
        });
    }
    Ok(config)
}

pub(super) fn assignments(inv: &mut Inventory, label: &str, data: Result<Vec<u8>>) -> Result<()> {
    let Some(equations) = optional(data.and_then(|bytes| {
        ensure!(
            !bytes.windows(12).take(16).any(|w| w == b"moAssembly_c"),
            Refusal::InvalidInput {
                message: "missing assembly tree".into()
            }
        );
        equations(&bytes)
    }))?
    else {
        inv.transfers.push(
            Transfer::imported(
                label,
                "history",
                Outcome::Missing,
                "solidworks_inventory_incomplete",
            )
            .detail("The saved equation archive is unreadable."),
        );
        return Ok(());
    };

    if !equations.is_empty() {
        if inv
            .solidworks_history
            .last()
            .is_none_or(|h| h.document != label)
        {
            inv.solidworks_history.push(SolidworksHistory {
                document: label.into(),
                configuration: None,
                features: vec![],
                equations,
            });
        } else if let Some(history) = inv.solidworks_history.last_mut() {
            history.equations = equations;
        }
    }
    Ok(())
}
