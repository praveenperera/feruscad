//! Resolve supplied members by basename and verify each recorded document ID before placement

mod assembly;
mod history;
pub(super) mod relationships;
mod segment;
mod storage;

pub use history::{InventorHistory, InventorParameter};
pub use storage::inventor_members;

use super::bytes::Reader;
use crate::{
    ExactBody, ExchangeError, Format, Input, Inventory, Item, Model, Outcome, Refusal, Transfer,
    exact::ExactAssembly,
};
use assembly::DocumentId;
use eyre::{Result, WrapErr, ensure};
use feruscad_kernel::{Placement, check_budget};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

fn extension(name: &str) -> Option<Format> {
    match Format::from_extension(name.rsplit_once('.')?.1)? {
        format @ (Format::Ipt | Format::Iam) => Some(format),
        _ => None,
    }
}

/// Identify an Inventor input for dependency discovery, including unnamed compound files
pub fn inventor_format(name: &str, bytes: &[u8]) -> Option<Format> {
    detect(name, bytes, bytes.len())
        .ok()
        .flatten()
        .map(|source| source.format)
}

pub(crate) struct Detected {
    format: Format,
    allowance: storage::Allowance,
}

pub(crate) fn detect(name: &str, bytes: &[u8], limit: usize) -> Result<Option<Detected>, Refusal> {
    let mut allowance = storage::Allowance::new(limit);
    let format = if let Some(format) = extension(name) {
        Some(format)
    } else if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        match storage::identify(bytes, &mut allowance) {
            Ok(format) => format,
            Err(error) => match error.downcast::<Refusal>() {
                Ok(reason) => return Err(reason),
                Err(_) => None,
            },
        }
    } else {
        None
    };
    Ok(format.map(|format| Detected { format, allowance }))
}

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or_default()
}

fn text(r: &mut Reader<'_>) -> Result<String> {
    let len = r.count()?;
    ensure!(len <= 32768, "overlong Inventor string");
    let units = r
        .take(len * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    Ok(char::decode_utf16(units).collect::<Result<_, _>>()?)
}

#[derive(Clone)]
enum Document {
    Part(Range<usize>),
    Assembly(Rc<[assembly::Occurrence]>),
}

struct Definition {
    body: ExactBody,
    places: Vec<Placement>,
}

struct Import<'a> {
    supplied: HashMap<String, Input<'a>>,
    decoded: HashMap<String, (Option<DocumentId>, Document)>,
    member_ids: HashMap<String, DocumentId>,
    active: HashSet<String>,
    definitions: Vec<Definition>,
    allowance: storage::Allowance,
    missing: BTreeSet<String>,
    visits: usize,
}

impl<'a> Import<'a> {
    fn load(&mut self, name: &str, input: Input<'a>, inv: &mut Inventory) -> Result<Document> {
        let expected = self.member_ids.get(name).copied();
        if let Some((actual, doc)) = self.decoded.get(name) {
            // a later subassembly can supply the first ID for an already decoded member
            if let Some(id) = expected {
                id.verify(*actual, name)?;
            }
            return Ok(doc.clone());
        }
        let label = basename(input.name);
        let format = extension(name).unwrap_or(inv.format);
        let (actual, file) = storage::read(
            input.bytes,
            &mut self.allowance,
            inv,
            label,
            format,
            expected,
        )
        .wrap_err_with(|| format!("reading {label}"))?;
        let doc = match file {
            storage::File::Assembly(members) => Document::Assembly(members.into()),
            storage::File::Part(bodies) => {
                let start = self.definitions.len();
                for (n, body) in bodies.into_iter().enumerate() {
                    let id = format!("body{}", self.definitions.len() + 1);
                    inv.items.push(Item {
                        id,
                        name: format!("{label} #{}", n + 1),
                        occurrences: vec![],
                        missing: None,
                    });
                    self.definitions.push(Definition {
                        body,
                        places: vec![],
                    });
                }
                Document::Part(start..self.definitions.len())
            }
        };
        self.decoded.insert(name.to_owned(), (actual, doc.clone()));
        Ok(doc)
    }

    fn visit(
        &mut self,
        name: &str,
        parent: Placement,
        path: &str,
        inv: &mut Inventory,
    ) -> Result<()> {
        check_budget()?;
        self.visits += 1;
        ensure!(
            self.visits <= 16384 && self.active.len() < 32 && path.len() <= 4096,
            Refusal::LimitExceeded
        );
        let Some(&input) = self.supplied.get(name) else {
            self.missing.insert(name.to_owned());
            return Ok(());
        };
        ensure!(self.active.insert(name.into()), "cyclic assembly at {name}");
        match self.load(name, input, inv)? {
            Document::Part(range) => {
                for index in range {
                    ensure!(inv.occurrences.known < 16384, Refusal::LimitExceeded);
                    let item = &mut inv.items[index];
                    item.occurrences.push(format!(
                        "{}@{}",
                        item.id,
                        if path.is_empty() { "1" } else { path }
                    ));
                    self.definitions[index].places.push(parent);
                    inv.occurrences.known += 1;
                }
            }
            Document::Assembly(links) => {
                for link in links.iter() {
                    assembly::check_member_id(
                        &mut self.member_ids,
                        &link.member,
                        link.document_id,
                    )?;
                    let child = if path.is_empty() {
                        link.label.clone()
                    } else {
                        format!("{path}/{}", link.label)
                    };
                    let world = Placement::new(link.local.then(parent).map())?;
                    self.visit(&link.member, world, &child, inv)
                        .wrap_err_with(|| format!("occurrence {child}"))?;
                }
            }
        }
        self.active.remove(name);
        Ok(())
    }

    fn resolve(
        mut self,
        primary: Input<'a>,
        dependencies: &[Input<'a>],
        inv: &mut Inventory,
    ) -> Result<ExactAssembly> {
        for input in std::iter::once(&primary).chain(dependencies) {
            let name = basename(input.name).to_ascii_lowercase();
            ensure!(
                self.supplied.insert(name.clone(), *input).is_none(),
                "ambiguous supplied member {name}"
            );
        }
        self.visit(
            &basename(primary.name).to_ascii_lowercase(),
            Placement::STILL,
            "",
            inv,
        )?;
        if !self.missing.is_empty() {
            return Err(Refusal::MissingMembers {
                members: self.missing.into_iter().collect(),
                skipped: vec![],
            }
            .into());
        }
        let mut model = ExactAssembly::new()?;
        for (item, def) in inv.items.iter().zip(self.definitions) {
            check_budget()?;
            model = model.with_body(&item.id, def.body, def.places)?;
        }
        inv.definitions.known = inv.items.len();
        Ok(model)
    }
}

pub(crate) fn open(
    primary: Input<'_>,
    dependencies: &[Input<'_>],
    Detected { format, allowance }: Detected,
) -> Result<(Inventory, Model), ExchangeError> {
    let mut inv = Inventory::new(primary.name, format, Some(10.));
    let mut notice = |property, outcome, reason, text: &str| {
        inv.transfers
            .push(Transfer::imported("document", property, outcome, reason).detail(text));
    };
    notice(
        "history",
        Outcome::Unsupported,
        "inventor_read_only_history",
        "Parameters, sketches and features are read-only. No equations, constraints or feature replay.",
    );
    notice(
        "appearance",
        Outcome::Unsupported,
        "inventor_metadata_omitted",
        "Colors, materials, properties and annotations omitted.",
    );
    notice(
        "units",
        Outcome::Translated,
        "physical_scale_to_mm",
        "Inventor stores lengths in cm. Imported geometry uses mm.",
    );
    notice(
        "validation",
        Outcome::Unsupported,
        "no_native_validation",
        "0 native Inventor runs",
    );
    if format == Format::Iam {
        notice(
            "assembly",
            Outcome::Translated,
            "inventor_saved_placements",
            "Saved rigid placements only. Nested groups are flattened. Mates and model states are not replayed.",
        );
    }
    let import = Import {
        supplied: HashMap::new(),
        decoded: HashMap::new(),
        member_ids: HashMap::new(),
        active: HashSet::new(),
        definitions: vec![],
        allowance,
        missing: BTreeSet::new(),
        visits: 0,
    };
    match import.resolve(primary, dependencies, &mut inv) {
        Ok(model) => {
            inv.transfers.push(
                Transfer::imported(
                    "document",
                    "geometry",
                    Outcome::Translated,
                    "fixed_imported_brep",
                )
                .detail("Saved solids with fixed boundaries."),
            );
            Ok((inv, Model::Inventor(Box::new(model))))
        }
        Err(error) => {
            let reason =
                error
                    .downcast_ref::<Refusal>()
                    .cloned()
                    .unwrap_or_else(|| Refusal::InvalidInput {
                        message: format!("Inventor: {error:#}"),
                    });
            inv.occurrences.unknown += 1;
            inv.definitions.known = inv.items.len();
            inv.transfers.push(
                Transfer::imported(
                    "document",
                    "geometry",
                    Outcome::Missing,
                    "inventor_incomplete",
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
