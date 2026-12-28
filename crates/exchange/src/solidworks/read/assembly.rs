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
    created: Option<u64>,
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
    pub created: Option<u64>,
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
            "swFile" => {
                let created = node
                    .get("swCreationTime")
                    .map(str::parse::<u64>)
                    .transpose()
                    .wrap_err("invalid component creation time")?;
                ensure!(
                    parent == Some("swHeader")
                        && files.insert(node.require("id")?, (node, created)).is_none(),
                    "ambiguous component file"
                );
            }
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
        root_file.0.require("swDocType")? == "ASSEMBLY",
        "not an assembly tree"
    );
    let mut tree = Tree {
        root: Instances::default(),
        nested: vec![],
        configuration: active.require("swName")?.into(),
        created: root_file.1,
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
                    .and_then(|(f, _)| f.get("swPath"))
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
            let &(file, created) = file.ok_or_eyre("missing component file")?;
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
                created,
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
struct Snapshot {
    active: HashMap<String, Vec<Placement>>,
    suppressed: Vec<Option<String>>,
}

impl From<&Instances> for Snapshot {
    fn from(instances: &Instances) -> Self {
        let mut active: HashMap<String, Vec<Placement>> = HashMap::new();
        for link in &instances.links {
            active
                .entry(link.member.clone())
                .or_default()
                .push(link.place);
        }
        let mut suppressed: Vec<_> = instances
            .suppressed
            .iter()
            .map(|(_, name)| name.clone())
            .collect();
        suppressed.sort_unstable();
        Self { active, suppressed }
    }
}

const MAX_MATCH_COMPARISONS: usize = 500_000;

impl Snapshot {
    fn agrees(&self, other: &Self, comparisons: &mut usize) -> Result<bool> {
        if self.suppressed != other.suppressed || self.active.len() != other.active.len() {
            return Ok(false);
        }
        for (member, places) in &self.active {
            let Some(saved) = other.active.get(member) else {
                return Ok(false);
            };
            if !match_copies(places, saved, comparisons)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn exact_key(p: Placement) -> [u64; 12] {
    let m = p.map();
    let k = |v: f64| if v == 0.0 { 0 } else { v.to_bits() };
    [
        k(m.x.x),
        k(m.x.y),
        k(m.x.z),
        k(m.y.x),
        k(m.y.y),
        k(m.y.z),
        k(m.z.x),
        k(m.z.y),
        k(m.z.z),
        k(m.origin.x),
        k(m.origin.y),
        k(m.origin.z),
    ]
}

fn cell(p: Placement) -> Option<(i64, i64, i64)> {
    let o = p.map().origin;
    if o.x.abs() <= 1e9 && o.y.abs() <= 1e9 && o.z.abs() <= 1e9 {
        Some((
            (o.x * 1e6).floor() as i64,
            (o.y * 1e6).floor() as i64,
            (o.z * 1e6).floor() as i64,
        ))
    } else {
        None
    }
}

fn close(a: Placement, b: Placement) -> bool {
    let (a, b) = (a.map(), b.map());
    a.origin.distance_to(b.origin) <= 1e-6
        && [a.x - b.x, a.y - b.y, a.z - b.z]
            .into_iter()
            .all(|d| d.x.abs() <= 1e-9 && d.y.abs() <= 1e-9 && d.z.abs() <= 1e-9)
}

// a copy may have two candidates within rounding tolerance. Reassign its
// match if another copy needs that position. Each saved copy can be used once
fn match_copies(
    places: &[Placement],
    saved: &[Placement],
    comparisons: &mut usize,
) -> Result<bool> {
    if places.len() != saved.len() {
        return Ok(false);
    }
    let mut exact: HashMap<[u64; 12], usize> = HashMap::with_capacity(saved.len());
    for &p in saved {
        *exact.entry(exact_key(p)).or_default() += 1;
    }
    let mut all_exact = true;
    for &p in places {
        if let Some(count) = exact.get_mut(&exact_key(p))
            && *count > 0
        {
            *count -= 1;
        } else {
            all_exact = false;
            break;
        }
    }
    if all_exact {
        return Ok(true);
    }
    let grid = if places.iter().chain(saved).all(|&p| cell(p).is_some()) {
        let mut map: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(saved.len());
        for (j, &p) in saved.iter().enumerate() {
            map.entry(cell(p).unwrap()).or_default().push(j);
        }
        Some(map)
    } else {
        None
    };
    let mut owner = vec![None; places.len()];
    let mut assigned = vec![None; places.len()];
    for start in 0..places.len() {
        check_budget()?;
        if owner[start].is_none() && close(places[start], saved[start]) {
            owner[start] = Some(start);
            assigned[start] = Some(start);
            continue;
        }
        let mut pending = vec![start];
        let mut via = vec![None; places.len()];
        let mut free = 'search: loop {
            let Some(i) = pending.pop() else {
                return Ok(false);
            };
            check_budget()?;
            if let Some(map) = &grid {
                let (cx, cy, cz) = cell(places[i]).unwrap();
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let Some(bucket) = map.get(&(cx + dx, cy + dy, cz + dz)) else {
                                continue;
                            };
                            for &j in bucket {
                                *comparisons += 1;
                                ensure!(
                                    *comparisons <= MAX_MATCH_COMPARISONS,
                                    Refusal::LimitExceeded
                                );
                                if via[j].is_some() || !close(places[i], saved[j]) {
                                    continue;
                                }
                                via[j] = Some(i);
                                if let Some(previous) = owner[j] {
                                    pending.push(previous);
                                } else {
                                    break 'search j;
                                }
                            }
                        }
                    }
                }
            } else {
                for (j, &candidate) in saved.iter().enumerate() {
                    *comparisons += 1;
                    ensure!(
                        *comparisons <= MAX_MATCH_COMPARISONS,
                        Refusal::LimitExceeded
                    );
                    if via[j].is_some() || !close(places[i], candidate) {
                        continue;
                    }
                    via[j] = Some(i);
                    if let Some(previous) = owner[j] {
                        pending.push(previous);
                    } else {
                        break 'search j;
                    }
                }
            }
        };
        while let Some(i) = via[free] {
            owner[free] = Some(i);
            let Some(previous) = assigned[i].replace(free) else {
                break;
            };
            free = previous;
        }
    }
    Ok(true)
}

struct Source {
    path: Rc<str>,
    created: Option<u64>,
    warned: bool,
}

#[derive(Default)]
pub(super) struct References {
    supplied: HashMap<String, Snapshot>,
    supplied_created: HashMap<String, u64>,
    nested: Vec<(String, Snapshot)>,
    sources: HashMap<String, Source>,
}

impl References {
    pub fn record_supplied(&mut self, label: &str, created: Option<u64>) -> Result<()> {
        if let Some(time) = created {
            let key = label.to_ascii_lowercase();
            ensure!(
                *self.supplied_created.entry(key.clone()).or_insert(time) == time,
                "conflicting creation times for {key}"
            );
        }
        Ok(())
    }

    // rounding tolerances are not transitive. Compare each parent's records
    // with the supplied subassembly, never with another parent
    pub fn verify(&self) -> Result<()> {
        for (member, source) in &self.sources {
            if let (Some(expected), Some(&actual)) =
                (source.created, self.supplied_created.get(member))
            {
                ensure!(
                    expected == actual,
                    "conflicting creation times for {member}"
                );
            }
        }
        let mut comparisons = 0usize;
        for (name, reference) in &self.nested {
            check_budget()?;
            let saved = self
                .supplied
                .get(name)
                .ok_or_else(|| eyre::eyre!("unresolved nested assembly {name}"))?;
            ensure!(
                reference.agrees(saved, &mut comparisons)?,
                "nested references disagree for {name}"
            );
        }
        Ok(())
    }

    pub fn register(&mut self, label: &str, tree: &Tree, inv: &mut Inventory) -> Result<()> {
        let root = label.to_ascii_lowercase();
        self.supplied
            .insert(root.clone(), Snapshot::from(&tree.root));
        self.nested.extend(
            tree.nested
                .iter()
                .map(|(name, instances)| (name.clone(), Snapshot::from(instances))),
        );
        for (name, instances) in std::iter::once((&root, &tree.root)).chain(
            tree.nested
                .iter()
                .map(|(name, instances)| (name, instances)),
        ) {
            check_budget()?;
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
                let source = self
                    .sources
                    .entry(link.member.clone())
                    .or_insert_with(|| Source {
                        path: link.path.clone(),
                        created: link.created,
                        warned: false,
                    });
                if let Some(time) = link.created {
                    ensure!(
                        *source.created.get_or_insert(time) == time,
                        "conflicting creation times for {}",
                        link.member
                    );
                }
                if source.path != link.path && !source.warned {
                    source.warned = true;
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
    active_config: Option<u32>,
    check: &mut features::Check,
) -> Result<usize> {
    for path in file
        .names()
        .filter(|p| super::storage::feature_bodies(p).is_some())
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        let data = file.read(&path, allowance)?;
        ensure!(
            super::storage::empty_feature_bodies(&path, &data),
            "assembly-level geometry stream {path}"
        );
    }
    let mut ghosts = 0;
    for path in file
        .names()
        .filter(|p| p.starts_with("contents/"))
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        if super::storage::feature_bodies(&path).is_some() {
            continue;
        }
        if path
            .strip_suffix("-ghostpartition")
            .and_then(super::configuration)
            .is_some()
        {
            let data = file.read(&path, allowance)?;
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
        let (kind, active) = if super::configuration(&path).is_some() {
            (features::Archive::Document, false)
        } else if path == "contents/resolvedfeatures" {
            (features::Archive::Resolved, true)
        } else if let Some(id) = path
            .strip_suffix("-resolvedfeatures")
            .and_then(super::configuration)
        {
            (features::Archive::Resolved, active_config == Some(id))
        } else {
            continue;
        };
        check.archive(kind, active, &file.read(&path, allowance)?)?;
    }
    Ok(ghosts)
}
