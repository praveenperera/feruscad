//! Import saved SOLIDWORKS boundaries and rigid component placements

mod assembly;
mod features;
mod history;
mod partition;
pub(super) mod relationships;
mod storage;
mod xml;

pub use history::{SolidworksDimension, SolidworksFeature, SolidworksHistory};

use crate::{
    ExchangeError, Format, Input, Inventory, Item, Model, Outcome, Refusal, Transfer,
    placed::ExactAssembly, select::Colors,
};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::{MOST_BYTES, ParasolidReadError};
use feruscad_kernel::{Painted, Placement, Solid, check_budget};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};
use storage::{Allowance, Storage, TREE};

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or_default()
}

fn failure(error: eyre::Report) -> Refusal {
    error
        .downcast_ref::<Refusal>()
        .cloned()
        .unwrap_or_else(|| Refusal::InvalidInput {
            message: format!("SOLIDWORKS: {error:#}"),
        })
}

fn configuration(path: &str) -> Option<u32> {
    let suffix = path.strip_prefix("contents/config-")?;
    let number = suffix.strip_suffix("-partition").unwrap_or(suffix);
    let id = number.parse::<u32>().ok()?;
    (number == id.to_string()).then_some(id)
}

pub(crate) struct Detected<'a> {
    file: Storage<'a>,
    format: Format,
    allowance: Allowance,
}

fn identify(file: &Storage<'_>) -> Option<Format> {
    if file.has(TREE) {
        Some(Format::Sldasm)
    } else if file.names().any(|path| configuration(path).is_some()) {
        Some(Format::Sldprt)
    } else {
        None
    }
}

pub(crate) fn detect(bytes: &[u8], limit: usize) -> Result<Option<Detected<'_>>, Refusal> {
    let file = match Storage::open(bytes) {
        Ok(Some(file)) => file,
        Ok(None) => return Ok(None),
        Err(e) if e.downcast_ref::<Refusal>().is_some() => return Err(failure(e)),
        Err(_) => return Ok(None),
    };
    Ok(identify(&file).map(|format| Detected {
        format,
        file,
        allowance: Allowance::new(limit),
    }))
}

/// Identify a SOLIDWORKS part or assembly by its streams even under another name
pub fn solidworks_format(_name: &str, bytes: &[u8]) -> Option<Format> {
    detect(bytes, MOST_BYTES)
        .ok()
        .flatten()
        .map(|source| source.format)
}

/// Distinct active direct sibling basenames, in lowercase, without following saved paths
///
/// Use [`solidworks_members_within`] to share a byte limit across assemblies
pub fn solidworks_members(bytes: &[u8]) -> Result<Vec<String>, Refusal> {
    let mut remaining = MOST_BYTES;
    solidworks_members_within(bytes, &mut remaining)
}

/// List direct siblings as in [`solidworks_members`], charging stored and expanded
/// component tree bytes to `remaining` even if the tree is invalid. Each lookup
/// also enforces the reader's 128 MiB cap and 16 MiB per-list cap, so
/// [`Refusal::LimitExceeded`] can occur while `remaining` is still nonzero
pub fn solidworks_members_within(
    bytes: &[u8],
    remaining: &mut usize,
) -> Result<Vec<String>, Refusal> {
    let mut source = detect(bytes, *remaining)?.ok_or(Refusal::UnsupportedFormat)?;
    if source.format == Format::Sldprt {
        return Ok(vec![]);
    }
    let before = source.allowance.remaining();
    let data = source.file.read(TREE, &mut source.allowance);
    *remaining -= before - source.allowance.remaining();
    let data = data.map_err(failure)?;
    Ok(assembly::tree(&data)
        .map_err(failure)?
        .root
        .links
        .into_iter()
        .map(|link| link.member)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// The shared reader returns a kernel solid. Only IPT needs separate trim tables
#[derive(Debug)]
pub(crate) struct Body {
    solid: Arc<Solid>,
    colors: Colors,
    #[cfg(feature = "inventor")]
    trims: std::sync::OnceLock<crate::ExactBody>,
}

impl crate::placed::BoundarySource for Body {
    fn colors(&self) -> Colors {
        self.colors
    }

    fn solid(&self) -> &Arc<Solid> {
        &self.solid
    }
    #[cfg(feature = "inventor")]
    fn boundary_source(&self) -> crate::select::Boundary<'_> {
        crate::select::Boundary::Solidworks(self)
    }
}

#[cfg(feature = "inventor")]
impl Body {
    pub(crate) fn for_ipt(&self) -> Result<&crate::ExactBody> {
        use feruscad_files::{IgesAssembly, PartName, read_iges, write_iges};
        use feruscad_kernel::Tolerance;
        if let Some(body) = self.trims.get() {
            return Ok(body);
        }
        // recover shared trims through the portable exact boundary writer
        let mut assembly = IgesAssembly::new();
        assembly.part(PartName::from_label("solid")?, &self.solid);
        let file = write_iges(&assembly)?;
        ensure!(
            file.report.faceted == 0 && file.report.splines == 0,
            "IPT needs analytic faces"
        );
        let mut model = read_iges(file.text().as_bytes())?;
        ensure!(
            model.report.losses.is_empty() && model.bodies.len() == 1,
            "incomplete trim recovery"
        );
        let trim = model.bodies.remove(0).boundary;
        let body = crate::ExactBody::with_point_loops(trim, HashMap::new(), Tolerance::STANDARD)?;
        ensure!(
            crate::exact::matches(&self.solid.topology()?, &body.solid.topology()?)?,
            "IPT trim recovery changed the source topology"
        );
        crate::exact::check_volume(&self.solid, &body.solid, 0.02)?;
        check_budget()?;
        Ok(self.trims.get_or_init(|| body))
    }
}

struct Definition {
    shape: Painted,
    body: Body,
    places: Vec<Placement>,
}

#[derive(Clone)]
enum Document {
    Part(Rc<[(usize, Placement)]>),
    Assembly(Rc<[assembly::Link]>),
}

struct Import<'a> {
    supplied: HashMap<String, Input<'a>>,
    decoded: HashMap<String, Document>,
    active: HashSet<String>,
    missing: BTreeSet<String>,
    definitions: Vec<Definition>,
    references: assembly::References,
    visits: usize,
    allowance: Allowance,
    inv: Inventory,
}

impl<'a> Import<'a> {
    fn part(&mut self, label: &str, data: &[u8]) -> Result<Document> {
        let model = partition::read(data, &mut self.allowance)?;
        for missing in model.report.missing {
            ensure!(
                matches!(missing.reason, ParasolidReadError::NonSolid),
                "unsupported body {}: {}",
                missing.id,
                missing.reason
            );
            self.inv.transfers.push(
                Transfer::imported(
                    label,
                    "geometry",
                    Outcome::Unsupported,
                    "solidworks_non_solid_body",
                )
                .detail(format!("Non-solid body {} omitted", missing.id)),
            );
        }
        ensure!(!model.bodies.is_empty(), "no closed solid");
        let mut lost: HashSet<_> = model.report.missing_colors.into_iter().collect();
        let color_loss = |item: &str, count| {
            Transfer::imported(item, "color", Outcome::Missing, "parasolid_color_lost")
                .detail(format!("{count} unavailable records"))
        };
        let names = model.report.missing_names.len();
        if names != 0 {
            self.inv.transfers.push(
                Transfer::imported(label, "name", Outcome::Missing, "parasolid_name_lost")
                    .detail(format!("{names} unavailable records")),
            );
        }
        let mut index = HashMap::new();
        for (n, body) in model.bodies.into_iter().enumerate() {
            check_budget()?;
            let i = self.definitions.len();
            ensure!(i < 16384, Refusal::LimitExceeded);
            let shape = body.painted()?;
            index.insert(body.id, i);
            let id = format!("body{}", i + 1);
            let before = lost.len();
            lost.remove(&body.id);
            for (face, _) in &body.faces {
                lost.remove(face);
            }
            let colors = if before == lost.len() {
                Colors::Exact
            } else {
                self.inv
                    .transfers
                    .push(color_loss(&id, before - lost.len()));
                Colors::Incomplete
            };
            self.inv
                .transfers
                .extend(Transfer::boundary_repairs(&id, body.repair));
            self.inv.items.push(Item {
                id,
                name: body.name.unwrap_or_else(|| format!("{label} #{}", n + 1)),
                occurrences: vec![],
                missing: None,
            });
            self.definitions.push(Definition {
                shape,
                body: Body {
                    solid: Arc::new(body.solid),
                    colors,
                    #[cfg(feature = "inventor")]
                    trims: Default::default(),
                },
                places: vec![],
            });
        }
        if !lost.is_empty() {
            self.inv.transfers.push(color_loss(label, lost.len()));
        }
        let instances = model
            .occurrences
            .into_iter()
            .map(|instance| (index[&instance.body], instance.placement))
            .collect();
        Ok(Document::Part(instances))
    }

    fn load(
        &mut self,
        label: &str,
        mut file: Storage<'_>,
        format: Format,
        component: bool,
    ) -> Result<Document> {
        let mut check = features::Check::default();
        let role = if format == Format::Sldasm {
            history::Role::Assembly(&mut check)
        } else if component {
            history::Role::Component
        } else {
            history::Role::Standalone
        };
        let config = history::inspect(role, &mut file, label, &mut self.allowance, &mut self.inv)?;
        if component && file.has(storage::FEATURES) {
            ensure!(
                config
                    .name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case("default")),
                "unverified or non-default saved component {label}"
            );
        }
        if format == Format::Sldasm {
            let tree = assembly::tree(&file.read(TREE, &mut self.allowance)?)?;
            ensure!(
                config
                    .name
                    .as_ref()
                    .is_none_or(|name| name == &tree.configuration),
                "inconsistent active assembly configuration"
            );
            ensure!(
                !component || tree.configuration.eq_ignore_ascii_case("default"),
                "non-default subassembly"
            );
            if let (Some(a), Some(b)) = (tree.created, config.created) {
                ensure!(a == b, "conflicting creation times for {label}");
            }
            if component {
                self.references
                    .record_supplied(label, tree.created.or(config.created))?;
            }
            self.references.register(label, &tree, &mut self.inv)?;
            for (id, _) in tree.root.suppressed {
                self.inv.transfers.push(
                    Transfer::imported(
                        label,
                        "occurrence",
                        Outcome::Unsupported,
                        "solidworks_suppressed_occurrence",
                    )
                    .detail(format!("Suppressed occurrence {id} omitted")),
                );
            }
            let resolved_ids = file
                .names()
                .filter_map(|p| p.strip_suffix("-resolvedfeatures").and_then(configuration))
                .collect::<BTreeSet<_>>();
            let active_config = config
                .id
                .or_else(|| (resolved_ids.len() == 1 && resolved_ids.contains(&0)).then_some(0));
            let ghosts = assembly::check_geometry(
                &mut file,
                &mut self.allowance,
                active_config,
                &mut check,
            )?;
            if matches!(check, features::Check::Unchecked) {
                let missing = Transfer::imported(
                    label,
                    "geometry",
                    Outcome::Missing,
                    "solidworks_assembly_features_unchecked",
                );
                self.inv.transfers.push(missing.detail(
                    "No active resolved feature archive or populated keyword index is available to check for assembly cuts.",
                ));
            }
            if ghosts != 0 {
                self.inv.transfers.push(
                    Transfer::imported(
                        label,
                        "geometry",
                        Outcome::Unsupported,
                        "solidworks_non_solid_body",
                    )
                    .detail(format!("Omitted {ghosts} non-solid ghost bodies")),
                );
            }
            return Ok(Document::Assembly(tree.root.links.into()));
        }
        ensure!(!config.assembly, "missing assembly instance tree");
        if component {
            self.references.record_supplied(label, config.created)?;
        }
        let ids = file
            .names()
            .filter_map(configuration)
            .collect::<BTreeSet<_>>();
        if component && !file.has(storage::FEATURES) {
            ensure!(
                ids.len() == 1 && ids.contains(&0),
                "cannot verify default configuration for {label}"
            );
        }
        let id = match config.id {
            Some(id) => id,
            None if ids.len() == 1 => *ids.first().ok_or_eyre("missing partition")?,
            None => bail!("ambiguous saved configuration"),
        };
        let path = format!("contents/config-{id}");
        let partition = format!("{path}-partition");
        let doc = if file.has(&partition) {
            if file.has(&path) {
                history::assignments(&mut self.inv, label, file.read(&path, &mut self.allowance))?;
            }
            let data = file.read(&partition, &mut self.allowance)?;
            self.part(label, &data)?
        } else {
            let data = file.read(&path, &mut self.allowance)?;
            self.part(label, &data)?
        };
        for fb in file
            .names()
            .filter(|p| storage::feature_bodies(p) == Some(id))
            .map(str::to_owned)
            .collect::<Vec<_>>()
        {
            let fb_data = file.read(&fb, &mut self.allowance)?;
            ensure!(
                storage::empty_feature_bodies(&fb, &fb_data),
                "imported feature bodies in {fb} are not supported"
            );
        }
        Ok(doc)
    }

    fn visit(
        &mut self,
        name: &str,
        format: Format,
        source: Option<Storage<'a>>,
        world: Placement,
        path: &str,
    ) -> Result<()> {
        check_budget()?;
        self.visits += 1;
        ensure!(
            self.visits <= 16384 && self.active.len() < 32 && path.len() <= 1024,
            Refusal::LimitExceeded
        );
        let Some(&input) = self.supplied.get(name) else {
            self.missing.insert(name.into());
            return Ok(());
        };
        ensure!(self.active.insert(name.into()), "cyclic assembly at {name}");
        let doc = if let Some(doc) = self.decoded.get(name) {
            doc.clone()
        } else {
            let component = source.is_none();
            let file = match source {
                Some(file) => file,
                None => Storage::open(input.bytes)
                    .wrap_err_with(|| format!("opening {name}"))?
                    .ok_or_else(|| eyre::eyre!("invalid supplied member {name}"))?,
            };
            ensure!(
                identify(&file) == Some(format),
                "wrong component type for {name}"
            );
            let doc = self
                .load(basename(input.name), file, format, component)
                .wrap_err_with(|| format!("reading {name}"))?;
            self.decoded.insert(name.into(), doc.clone());
            doc
        };
        match doc {
            Document::Part(instances) => {
                for (i, &(index, local)) in instances.iter().enumerate() {
                    ensure!(self.inv.occurrences.known < 16384, Refusal::LimitExceeded);
                    let item = &mut self.inv.items[index];
                    item.occurrences
                        .push(format!("{}@{path}{}", item.id, i + 1));
                    self.definitions[index]
                        .places
                        .push(Placement::new(local.then(world).map())?);
                    self.inv.occurrences.known += 1;
                }
            }
            Document::Assembly(links) => {
                for link in links.iter() {
                    self.visit(
                        &link.member,
                        link.format,
                        None,
                        Placement::new(link.place.then(world).map())?,
                        &format!("{path}{}/", link.id),
                    )?;
                }
            }
        }
        self.active.remove(name);
        Ok(())
    }

    fn resolve(
        &mut self,
        primary: Input<'a>,
        dependencies: &[Input<'a>],
        file: Storage<'a>,
    ) -> Result<ExactAssembly<Body>> {
        for input in std::iter::once(&primary).chain(dependencies) {
            check_budget()?;
            let name = basename(input.name).to_ascii_lowercase();
            ensure!(
                self.supplied.insert(name.clone(), *input).is_none(),
                "ambiguous supplied member {name}"
            );
        }
        self.visit(
            &basename(primary.name).to_ascii_lowercase(),
            self.inv.format,
            Some(file),
            Placement::STILL,
            "",
        )?;
        if !self.missing.is_empty() {
            return Err(Refusal::MissingMembers {
                members: std::mem::take(&mut self.missing).into_iter().collect(),
                skipped: vec![],
            }
            .into());
        }
        self.references.verify()?;
        ensure!(self.inv.occurrences.known > 0, "no active occurrences");
        let mut model = ExactAssembly::new()?;
        for (item, def) in self.inv.items.iter().zip(self.definitions.drain(..)) {
            check_budget()?;
            model = model.with_definition(&item.id, def.body, def.shape, def.places)?;
        }
        Ok(model)
    }
}

pub(crate) fn open<'a>(
    primary: Input<'a>,
    dependencies: &[Input<'a>],
    Detected {
        file,
        format,
        allowance,
    }: Detected<'a>,
) -> Result<(Inventory, Model), ExchangeError> {
    let mut inv = Inventory::new(primary.name, format, Some(1000.));
    for (property, outcome, reason, detail) in [
        (
            "history",
            Outcome::Unsupported,
            "solidworks_read_only_history",
            "Saved indexes are read-only. No feature or equation replay.",
        ),
        (
            "appearance",
            Outcome::Unsupported,
            "solidworks_metadata_omitted",
            "Materials, annotations and document properties omitted.",
        ),
        (
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
            "Parasolid coordinates and placements converted from m to mm.",
        ),
        (
            "validation",
            Outcome::Unsupported,
            "no_native_validation",
            "0 native SOLIDWORKS runs",
        ),
    ] {
        inv.transfers
            .push(Transfer::imported("document", property, outcome, reason).detail(detail));
    }
    if format == Format::Sldasm {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "assembly",
                Outcome::Translated,
                "solidworks_saved_placements",
            )
            .detail("Saved rigid placements only. Groups flattened and mates omitted."),
        );
    }
    let mut import = Import {
        supplied: HashMap::new(),
        decoded: HashMap::new(),
        active: HashSet::new(),
        missing: BTreeSet::new(),
        definitions: vec![],
        references: Default::default(),
        visits: 0,
        allowance,
        inv,
    };
    let result = import.resolve(primary, dependencies, file);
    let mut inv = import.inv;
    inv.definitions.known = inv.items.len();
    match result {
        Ok(model) => {
            inv.transfers.push(Transfer::imported(
                "document",
                "geometry",
                Outcome::Translated,
                "fixed_imported_brep",
            ));
            Ok((inv, Model::Solidworks(Box::new(model))))
        }
        Err(error) => {
            let reason = failure(error);
            inv.occurrences.unknown += 1;
            inv.transfers.push(
                Transfer::imported(
                    "document",
                    "geometry",
                    Outcome::Missing,
                    "solidworks_incomplete",
                )
                .detail(reason.to_string()),
            );
            Err(ExchangeError::InvalidSource {
                reason,
                inventory: Box::new(inv),
            })
        }
    }
}
