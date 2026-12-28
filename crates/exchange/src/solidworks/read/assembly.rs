//! Active component references from the saved instance tree

use super::{basename, xml};
use crate::{Format, Refusal};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_kernel::{Affine, Placement, check_budget, v3};
use std::collections::{HashMap, HashSet};

pub(super) struct Link {
    pub id: u32,
    pub member: String,
    pub format: Format,
    pub place: Placement,
}

pub(super) struct Tree {
    pub links: Vec<Link>,
    pub suppressed: Vec<u32>,
    pub configuration: String,
}

fn placement(value: &str) -> Result<Placement> {
    // SOLIDWORKS multiplies row vectors on the left, in metres
    let mut numbers = value.split_ascii_whitespace();
    let mut m = [0.; 16];
    for component in &mut m {
        *component = numbers
            .next()
            .ok_or_eyre("short placement")?
            .parse::<f64>()?;
    }
    ensure!(
        numbers.next().is_none() && [m[3], m[7], m[11], m[15]] == [0., 0., 0., 1.],
        "invalid homogeneous placement"
    );
    let row = |i| v3(m[i], m[i + 1], m[i + 2]);
    Placement::new(Affine {
        x: row(0),
        y: row(4),
        z: row(8),
        origin: row(12) * 1000.,
    })
    .wrap_err("non-rigid placement")
}

fn member(path: &str) -> Result<String> {
    let name = basename(path);
    ensure!(
        name.len() <= 255
            && !name.starts_with('.')
            && name.trim() == name
            && !name.contains([':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control),
        "invalid component basename"
    );
    Ok(name.to_ascii_lowercase())
}

pub(super) fn tree(bytes: &[u8]) -> Result<Tree> {
    let nodes = xml::parse(bytes, "swSolidWorks")?;
    let mut files = HashMap::new();
    let mut models = HashMap::new();
    let mut ids = HashSet::new();
    let mut config = None;
    for (i, node) in nodes.iter().enumerate() {
        let parent = node.parent.map(|p| nodes[p].tag);
        match node.tag {
            "swFile" => ensure!(
                parent == Some("swHeader") && files.insert(node.require("id")?, node).is_none(),
                "ambiguous component file"
            ),
            "swModel" => ensure!(
                parent == Some("swModelList") && models.insert(node.require("id")?, i).is_none(),
                "ambiguous component model"
            ),
            "swConfiguration" => {
                ensure!(
                    parent == Some("swConfigurationList"),
                    "misplaced configuration"
                );
                if node.flag("swMostRecentConfiguration")? {
                    ensure!(
                        config.replace(node).is_none(),
                        "ambiguous active configuration"
                    );
                }
            }
            "swReference" => ensure!(parent == Some("swModel"), "misplaced component"),
            _ => (),
        }
    }
    let active = config.ok_or_eyre("missing active assembly configuration")?;
    let root = *models
        .get(active.require("swModelRef")?)
        .ok_or_eyre("missing root model")?;
    let root_file = files
        .get(nodes[root].require("swFileRef")?)
        .ok_or_eyre("missing root file")?;
    ensure!(
        root_file.require("swDocType")? == "ASSEMBLY",
        "not an assembly tree"
    );
    let mut tree = Tree {
        links: vec![],
        suppressed: vec![],
        configuration: active.require("swName")?.into(),
    };
    for node in nodes.iter().filter(|n| n.parent == Some(root)) {
        check_budget()?;
        ensure!(
            node.tag == "swReference",
            "unsupported assembly child {}",
            node.tag
        );
        let id = node.require("id")?.parse()?;
        ensure!(ids.insert(id), "duplicate occurrence {id}");
        ensure!(ids.len() <= 16384, Refusal::LimitExceeded);
        if node.flag("swSuppressed")? {
            tree.suppressed.push(id);
            continue;
        }
        ensure!(
            !node.flag("swIsVirtualComponent")?,
            "virtual component {id}"
        );
        let target = *models
            .get(node.require("swModelRef")?)
            .ok_or_eyre("missing component model")?;
        let model = &nodes[target];
        ensure!(
            model
                .get("swConfigurationName")
                .is_none_or(|n| n.eq_ignore_ascii_case("default")),
            "unsupported component configuration"
        );
        let file = files
            .get(model.require("swFileRef")?)
            .ok_or_eyre("missing component file")?;
        let member = member(file.require("swPath")?)?;
        let format = match file.require("swDocType")? {
            "ASSEMBLY" if member.ends_with(".sldasm") => Format::Sldasm,
            "PART" if member.ends_with(".sldprt") => Format::Sldprt,
            _ => bail!("invalid component type or filename {member}"),
        };
        tree.links.push(Link {
            id,
            member,
            format,
            place: placement(node.require("swTransform")?)?,
        });
    }
    Ok(tree)
}

// external placements are insufficient when an assembly carries its own
// boundaries or feature operations on the component solids
pub(super) fn check_geometry(
    file: &mut super::Storage<'_>,
    allowance: &mut super::Allowance,
) -> Result<()> {
    for index in 0..file.names.len() {
        let path = &file.names[index];
        if !path.starts_with("contents/") {
            continue;
        }
        ensure!(
            !path.contains("partition")
                && !path.contains("bodies")
                && !path.contains("body")
                && !path.contains("solid")
                && !path.contains("weld")
                && !path.contains("cut"),
            "assembly-level geometry stream {path}"
        );
        let config = super::configuration(path).is_some();
        if !config && !path.ends_with("-resolvedfeatures") {
            continue;
        }
        let path = path.clone();
        let data = file.read(&path, allowance)?;
        if data.is_empty() {
            continue;
        }
        if config {
            ensure!(
                data.starts_with(b"\xff\xff\x01\x00\x0c\x00moAssembly_c"),
                "unsupported assembly geometry"
            );
        }
        for (at, bytes) in data.windows(2).enumerate() {
            if at.is_multiple_of(16384) {
                check_budget()?;
            }
            if bytes == b"PS" && data[at..].starts_with(b"PS\0\0") {
                bail!("assembly-level Parasolid geometry");
            }
            if bytes == b"mo" {
                let class = &data[at + 2..];
                for kind in [
                    "Cut",
                    "Weld",
                    "Body",
                    "Cavity",
                    "BaseBody",
                    "CompBody",
                    "CompSolidBody",
                    "BlendCut",
                    "Extrusion",
                    "Boss",
                    "Hole",
                    "DeleteBody",
                    "MoveCopyBody",
                    "Fillet",
                    "Chamfer",
                    "Revolve",
                    "SweepCut",
                    "MirrorBody",
                ] {
                    ensure!(
                        !class.starts_with(kind.as_bytes()),
                        "assembly-level {kind} feature"
                    );
                }
            }
        }
    }
    Ok(())
}
