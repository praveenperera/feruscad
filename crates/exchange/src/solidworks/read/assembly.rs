//! Active component references from the saved instance tree

use super::{basename, features, partition, xml};
use crate::{Format, Inventory, Outcome, Refusal, Transfer};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::ParasolidReadError;
use feruscad_kernel::{Affine, Placement, check_budget, v3};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(super) struct Link {
    pub id: u32,
    pub member: String,
    pub format: Format,
    pub place: Placement,
    path: Rc<str>,
    hidden: bool,
}

#[derive(Default)]
pub(super) struct Instances {
    pub links: Vec<Link>,
    pub suppressed: Vec<(u32, Option<String>)>,
}

pub(super) struct Tree {
    pub root: Instances,
    nested: Vec<(String, Instances)>,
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
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut config = None;
    for (i, node) in nodes.iter().enumerate() {
        let parent = node.parent.map(|p| nodes[p].tag);
        if let Some(p) = node.parent
            && parent == Some("swModel")
        {
            children.entry(p).or_default().push(i);
        }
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
        root: Instances::default(),
        nested: vec![],
        configuration: active.require("swName")?.into(),
    };
    let mut paths: HashMap<&str, Rc<str>> = HashMap::new();
    let mut pending = vec![(root, String::new())];
    let mut seen = HashSet::new();
    let mut count = 0;
    while let Some((source, name)) = pending.pop() {
        if !seen.insert(source) {
            continue;
        }
        // a model stub refers to the separate file without giving local placements
        let Some(entries) = children.remove(&source) else {
            continue;
        };
        let mut instances = Instances::default();
        let mut ids = HashSet::new();
        for i in entries {
            check_budget()?;
            count += 1;
            ensure!(count <= 16384, Refusal::LimitExceeded);
            let node = &nodes[i];
            ensure!(
                node.tag == "swReference",
                "unsupported assembly child {}",
                node.tag
            );
            let id = node.require("id")?.parse()?;
            ensure!(ids.insert(id), "duplicate occurrence {id}");
            let target = node
                .get("swModelRef")
                .and_then(|key| models.get(key))
                .copied();
            let file = target
                .and_then(|t| nodes[t].get("swFileRef"))
                .and_then(|key| files.get(key));
            if node.flag("swSuppressed")? {
                let name = file
                    .and_then(|f| f.get("swPath"))
                    .filter(|path| path.len() <= 4096)
                    .and_then(|path| member(path).ok());
                instances.suppressed.push((id, name));
                continue;
            }
            ensure!(!node.flag("swFlexible")?, "flexible component {id}");
            ensure!(
                !node.flag("swIsVirtualComponent")?,
                "virtual component {id}"
            );
            let target = target.ok_or_eyre("missing component model")?;
            ensure!(
                nodes[target]
                    .get("swConfigurationName")
                    .is_none_or(|n| n.eq_ignore_ascii_case("default")),
                "unsupported component configuration"
            );
            let file = file.ok_or_eyre("missing component file")?;
            let path = file.require("swPath")?;
            ensure!(path.len() <= 4096, Refusal::LimitExceeded);
            let member = member(path)?;
            let path = paths
                .entry(path)
                .or_insert_with(|| path.replace('\\', "/").to_ascii_lowercase().into());
            let format = match file.require("swDocType")? {
                "ASSEMBLY" if member.ends_with(".sldasm") => {
                    pending.push((target, member.clone()));
                    Format::Sldasm
                }
                "PART" if member.ends_with(".sldprt") => {
                    ensure!(
                        !children.contains_key(&target),
                        "part has nested components"
                    );
                    Format::Sldprt
                }
                _ => bail!("invalid component type or filename {member}"),
            };
            instances.links.push(Link {
                id,
                member,
                format,
                place: placement(node.require("swTransform")?)?,
                path: Rc::clone(path),
                hidden: node.flag("swHidden")?,
            });
        }
        if source == root {
            tree.root = instances;
        } else {
            tree.nested.push((name, instances));
        }
    }
    Ok(tree)
}

// reference IDs belong to one file. Compare multisets of local placements,
// including repeated copies, across independently numbered component trees
#[derive(PartialEq)]
struct Snapshot {
    active: Vec<(String, Placement)>,
    suppressed: Vec<Option<String>>,
}

impl From<&Instances> for Snapshot {
    fn from(instances: &Instances) -> Self {
        let mut active: Vec<_> = instances
            .links
            .iter()
            .map(|link| (link.member.clone(), link.place))
            .collect();
        active.sort_unstable_by(|(a, p), (b, q)| {
            a.cmp(b).then_with(|| {
                let axes = |place: Placement| {
                    let m = place.map();
                    [m.x, m.y, m.z, m.origin].map(|v| [v.x, v.y, v.z])
                };
                // rigid placements contain only finite coordinates
                axes(*p).partial_cmp(&axes(*q)).expect("finite placement")
            })
        });
        let mut suppressed: Vec<_> = instances
            .suppressed
            .iter()
            .map(|(_, name)| name.clone())
            .collect();
        suppressed.sort_unstable();
        Self { active, suppressed }
    }
}

#[derive(Default)]
pub(super) struct References {
    instances: HashMap<String, Snapshot>,
    paths: HashMap<String, Rc<str>>,
    warned: HashSet<String>,
}

impl References {
    pub fn register(&mut self, label: &str, tree: &Tree, inv: &mut Inventory) -> Result<()> {
        let root = label.to_ascii_lowercase();
        for (name, instances) in std::iter::once((&root, &tree.root)).chain(
            tree.nested
                .iter()
                .map(|(name, instances)| (name, instances)),
        ) {
            check_budget()?;
            let snapshot = Snapshot::from(instances);
            if let Some(previous) = self.instances.get(name) {
                ensure!(
                    snapshot == *previous,
                    "nested references disagree for {name}"
                );
            } else {
                self.instances.insert(name.clone(), snapshot);
            }
            for link in &instances.links {
                if link.hidden {
                    inv.transfers.push(
                        Transfer::imported(
                            label,
                            "visibility",
                            Outcome::Unsupported,
                            "solidworks_hidden_occurrence",
                        )
                        .detail(format!(
                            "Hidden component {} in {name} (occurrence {}) imported as visible",
                            link.member, link.id
                        )),
                    );
                }
                let path = self
                    .paths
                    .entry(link.member.clone())
                    .or_insert_with(|| link.path.clone());
                if path != &link.path && self.warned.insert(link.member.clone()) {
                    let warning = Transfer::imported(
                        label,
                        "reference",
                        Outcome::Unsupported,
                        "solidworks_distinct_paths",
                    );
                    inv.transfers.push(warning.detail(format!(
                        "Different saved paths use {}. Check that both refer to the same component.",
                        link.member
                    )));
                }
            }
        }
        Ok(())
    }
}

// external placements are insufficient when an assembly carries its own
// boundaries or feature operations on the component solids
pub(super) fn check_geometry(
    file: &mut super::Storage<'_>,
    allowance: &mut super::Allowance,
) -> Result<usize> {
    let mut ghosts = 0;
    for index in 0..file.names.len() {
        let path = &file.names[index];
        if !path.starts_with("contents/") {
            continue;
        }
        if path
            .strip_suffix("-ghostpartition")
            .and_then(super::configuration)
            .is_some()
        {
            let data = file.read(&path.clone(), allowance)?;
            if !data.is_empty() {
                let model = partition::read(&data, allowance)
                    .wrap_err("unreadable assembly ghost partition")?;
                ensure!(
                    model.bodies.is_empty()
                        && model
                            .report
                            .missing
                            .iter()
                            .all(|body| matches!(body.reason, ParasolidReadError::NonSolid)),
                    "assembly-level solid in ghost partition"
                );
                ghosts += model.report.missing.len();
            }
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
        if !config && !path.ends_with("-resolvedfeatures") && path != "contents/resolvedfeatures" {
            continue;
        }
        let path = path.clone();
        let data = file.read(&path, allowance)?;
        if data.is_empty() {
            continue;
        }
        features::check(&data, config)?;
    }
    Ok(ghosts)
}
