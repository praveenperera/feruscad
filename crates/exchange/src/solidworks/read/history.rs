//! Read-only search records, separate from model reconstruction

use super::{
    features::Check,
    storage::{Allowance, FEATURES, KEYWORDS, Storage},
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

fn keywords(nodes: &[xml::Element<'_>]) -> Result<(Option<u64>, Vec<SolidworksFeature>)> {
    let created = nodes
        .first()
        .and_then(|node| node.get("id"))
        .and_then(|id| id.parse::<u64>().ok());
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
    Ok((created, features))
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
    pub created: Option<u64>,
    pub assembly: bool,
}

fn configuration(nodes: &[xml::Element<'_>]) -> Result<Configuration> {
    let mut active = None;
    let mut files = std::collections::HashMap::new();
    let mut models = std::collections::HashMap::new();
    for node in nodes {
        match node.tag {
            "swConfiguration" if node.flag("swMostRecentConfiguration")? => {
                ensure!(
                    active.replace(node).is_none(),
                    "ambiguous active configuration"
                );
            }
            "swFile" if node.parent.map(|p| nodes[p].tag) == Some("swHeader") => {
                if let Some(id) = node.get("id") {
                    let created = node
                        .get("swCreationTime")
                        .map(str::parse::<u64>)
                        .transpose()?;
                    files.insert(id, created);
                }
            }
            "swModel" if node.parent.map(|p| nodes[p].tag) == Some("swModelList") => {
                if let (Some(id), Some(file_ref)) = (node.get("id"), node.get("swFileRef")) {
                    models.insert(id, file_ref);
                }
            }
            _ => (),
        }
    }
    let created = active
        .and_then(|node| node.get("swModelRef"))
        .and_then(|model| models.get(model))
        .and_then(|file| files.get(file).copied().flatten())
        .or_else(|| {
            (files.len() == 1)
                .then(|| files.values().copied().flatten().next())
                .flatten()
        });
    Ok(Configuration {
        id: active
            .and_then(|node| node.get("swID"))
            .map(str::parse)
            .transpose()?,
        name: active
            .and_then(|node| node.get("swName"))
            .map(str::to_owned),
        created,
        assembly: nodes
            .iter()
            .any(|node| node.tag == "swFile" && node.get("swDocType") == Some("ASSEMBLY")),
    })
}

pub(super) enum Role<'a> {
    Standalone,
    Component,
    Assembly(&'a mut Check),
}

impl Role<'_> {
    // a saved part already includes its cuts. An assembly needs every
    // available index to rule out changes to the supplied component solids
    fn index<T>(
        &mut self,
        file: &mut Storage<'_>,
        allowance: &mut Allowance,
        path: &str,
        root: &str,
        parse: impl FnOnce(&[xml::Element<'_>]) -> Result<T>,
    ) -> Result<Option<T>> {
        if !file.has(path) {
            return Ok(None);
        }
        let required = matches!(self, Self::Assembly(_))
            || (matches!(self, Self::Component) && path == FEATURES);
        let data = file.read(path, allowance);
        let bytes = if required {
            data?
        } else if let Some(data) = optional(data)? {
            data
        } else {
            return Ok(None);
        };
        let nodes = match xml::parse(&bytes, root) {
            Ok(nodes) => nodes,
            Err(error) if required => return Err(error),
            Err(_) => {
                check_budget()?;
                return Ok(None);
            }
        };
        if let Self::Assembly(check) = self {
            check.xml(path == KEYWORDS, &nodes)?;
        }
        if required {
            parse(&nodes).map(Some)
        } else {
            optional(parse(&nodes))
        }
    }
}

#[derive(Default)]
struct SavedIndex {
    config: Configuration,
    features: Vec<SolidworksFeature>,
    incomplete: bool,
}

fn saved_index(nodes: &[xml::Element<'_>]) -> Result<SavedIndex> {
    let config = configuration(nodes)?;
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
            kind: node
                .get("swType")
                .or_else(|| node.get("swFeatureType"))
                .unwrap_or(node.tag)
                .into(),
            dimensions: vec![],
        });
    }
    Ok(SavedIndex {
        config,
        features,
        incomplete,
    })
}

pub(super) fn inspect(
    mut role: Role<'_>,
    file: &mut Storage<'_>,
    label: &str,
    allowance: &mut Allowance,
    inv: &mut Inventory,
) -> Result<Configuration> {
    let saved = role.index(file, allowance, FEATURES, "swSolidWorks", saved_index)?;
    let keywords = role.index(file, allowance, KEYWORDS, "Keywords", keywords)?;
    let incomplete = saved.as_ref().is_none_or(|saved| saved.incomplete) || keywords.is_none();
    let SavedIndex {
        mut config,
        mut features,
        ..
    } = saved.unwrap_or_default();
    if let Some((kw_created, kw_features)) = keywords {
        if config.created.is_none() {
            config.created = kw_created;
        }
        features.extend(kw_features);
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
