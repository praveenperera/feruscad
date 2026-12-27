use cadmpeg_ir::{
    CadIr,
    design::selection::OccurrencePath,
    ids::BodyId,
    products::{
        ExternalDocument, Occurrence, Presence, ProductDefinition, Storage, instance_bodies,
    },
    transform::Transform,
};
use eyre::{OptionExt, Result, ensure};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub(super) struct Instance {
    pub body: BodyId,
    pub path: OccurrencePath,
    pub world: Transform,
}

#[derive(Serialize)]
#[serde(tag = "reason", content = "detail")]
pub(super) enum Missing {
    Occurrence,
    Prototype,
    ExternalOrCloudOnly(ExternalDocument),
    Placement,
}

#[derive(Serialize)]
pub(super) struct Unresolved {
    pub path: OccurrencePath,
    #[serde(flatten)]
    pub cause: Missing,
}

#[derive(Default, Serialize)]
pub(super) struct Assembly {
    pub instances: Vec<Instance>,
    pub excluded: Vec<(OccurrencePath, &'static str)>,
    pub unresolved: Vec<Unresolved>,
}

impl Assembly {
    pub fn resolve(ir: &CadIr) -> Result<Self> {
        let mut result = Self::default();
        let bodies: HashMap<_, _> = ir
            .geometry
            .bodies
            .iter()
            .map(|b| (&b.id, b.transform))
            .collect();
        let definitions: HashMap<_, _> = ir
            .model
            .product_definitions
            .iter()
            .map(|d| (&d.id, d))
            .collect();
        let occurrences: HashMap<_, _> = ir.model.occurrences.iter().map(|o| (&o.id, o)).collect();
        let presence = Presence::new(ir);
        let mut add = |ids: &[BodyId], path: &OccurrencePath, parent: Transform| -> Result<()> {
            for id in ids {
                ensure!(result.instances.len() < 10000, "body instance limit");
                let local = bodies.get(id).ok_or_eyre("missing body")?;
                let world = match local {
                    Some(t) => parent.compose(*t)?,
                    None => parent,
                };
                result.instances.push(Instance {
                    body: id.clone(),
                    path: path.clone(),
                    world,
                });
            }
            Ok(())
        };
        // standalone kernel streams have no product table
        if definitions.is_empty() && occurrences.is_empty() {
            for body in &ir.geometry.bodies {
                add(
                    std::slice::from_ref(&body.id),
                    &OccurrencePath(vec![]),
                    Transform::identity(),
                )?;
            }
            return Ok(result);
        }
        let mut roots = ir.model.product_definitions.iter().filter(|d| d.is_root());
        let root = roots.next().ok_or_eyre("no assembly root")?;
        ensure!(roots.next().is_none(), "multiple assembly roots");
        let mut stack: Vec<(&ProductDefinition, Vec<&Occurrence>, Transform)> =
            vec![(root, vec![], Transform::identity())];
        let mut visited = 0;
        while let Some((definition, path, world)) = stack.pop() {
            let key = path.iter().map(|o| o.id.clone()).collect();
            let ids = instance_bodies(root, &path, |id| definitions.get(id).copied())
                .unwrap_or(&definition.bodies);
            add(ids, &key, world)?;
            for id in definition.occurrences.iter().rev() {
                visited += 1;
                ensure!(
                    visited <= 10000 && path.len() < 64,
                    "assembly traversal limit"
                );
                let key: OccurrencePath = path
                    .iter()
                    .map(|o| o.id.clone())
                    .chain([id.clone()])
                    .collect();
                let resolved = ir.resolved_occurrences(&key, None)?;
                let Some(level) = resolved.as_ref().and_then(|levels| levels.last()) else {
                    result.unresolved.push(Unresolved {
                        path: key,
                        cause: Missing::Occurrence,
                    });
                    continue;
                };
                if let Some(why) = presence.absence_of(id, &level.prototype, level.suppressed) {
                    result.excluded.push((key, why.stated()));
                    continue;
                }
                let Some(child) = definitions.get(&level.prototype) else {
                    result.unresolved.push(Unresolved {
                        path: key,
                        cause: Missing::Prototype,
                    });
                    continue;
                };
                if let Storage::External(link) = &child.storage {
                    result.unresolved.push(Unresolved {
                        path: key,
                        cause: Missing::ExternalOrCloudOnly(link.clone()),
                    });
                    continue;
                }
                let Some(local) = level.transform else {
                    result.unresolved.push(Unresolved {
                        path: key,
                        cause: Missing::Placement,
                    });
                    continue;
                };
                let mut nested = path.clone();
                let occurrence = occurrences.get(id).ok_or_eyre("missing occurrence")?;
                ensure!(!path.iter().any(|p| p.id == *id), "cyclic assembly");
                nested.push(*occurrence);
                stack.push((child, nested, world.compose(local)?));
            }
        }
        Ok(result)
    }
}
