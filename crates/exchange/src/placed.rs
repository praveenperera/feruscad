//! One kernel group per definition, with a child for each world placement

use eyre::Result;
use feruscad_kernel::{Assembly, Painted, Placement, Solid, check_budget};
use std::{collections::HashMap, sync::Arc};

pub(super) trait BoundarySource {
    fn solid(&self) -> &Arc<Solid>;
    fn colors(&self) -> crate::select::Colors;
    #[cfg(feature = "inventor")]
    fn boundary_source(&self) -> crate::select::Boundary<'_>;
}

#[derive(Debug)]
pub(super) struct ExactAssembly<B> {
    tree: Assembly,
    definitions: HashMap<String, (B, Painted, usize)>,
}

impl<B: BoundarySource> ExactAssembly<B> {
    pub fn new() -> Result<Self> {
        Ok(Self {
            tree: Assembly::new("assembly")?,
            definitions: HashMap::new(),
        })
    }

    pub fn with_definition(
        mut self,
        id: &str,
        body: B,
        shape: Painted,
        places: Vec<Placement>,
    ) -> Result<Self> {
        let mut group = Assembly::new(id)?;
        for (i, world) in places.into_iter().enumerate() {
            check_budget()?;
            let child = Assembly::new(&format!("{id}-{}", i + 1))?
                .with_shape(body.solid().clone())
                .with_placement(world);
            group = group.with_child(child)?;
        }
        self.tree = self.tree.with_child(group)?;
        self.definitions
            .insert(id.into(), (body, shape, self.tree.children().len() - 1));
        Ok(self)
    }

    pub fn definition(&self, id: &str) -> Option<(&B, &Painted, &[Assembly])> {
        let (body, paint, index) = self.definitions.get(id)?;
        Some((body, paint, self.tree.children()[*index].children()))
    }
}
