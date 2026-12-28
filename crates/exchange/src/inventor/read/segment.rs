//! Join metadata to RSe segment families by identifier, independent of display names

use super::{Reader, text};
use crate::{Format, Refusal, inventor::bytes::Id};
use eyre::{Result, ensure, eyre};
use feruscad_kernel::check_budget;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Segment {
    PartGeometry,
    PartDesign,
    PartGraphics,
    AssemblyGeometry,
    AssemblyDesign,
    AssemblyGraphics,
    Other,
}

impl Segment {
    pub fn format(self) -> Option<Format> {
        match self {
            Self::PartGeometry | Self::PartDesign | Self::PartGraphics => Some(Format::Ipt),
            Self::AssemblyGeometry | Self::AssemblyDesign | Self::AssemblyGraphics => {
                Some(Format::Iam)
            }
            Self::Other => None,
        }
    }

    fn family(kind: &str) -> Self {
        match kind.to_ascii_lowercase().as_str() {
            "pmbrepsegmenttype" => Self::PartGeometry,
            "pmdcsegmenttype" => Self::PartDesign,
            "pmgrxsegmenttype" => Self::PartGraphics,
            "ambrepsegmenttype" => Self::AssemblyGeometry,
            "amdcsegmenttype" => Self::AssemblyDesign,
            "amgrxsegmenttype" => Self::AssemblyGraphics,
            _ => Self::Other,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "pmgraphicssegment" => Self::PartGraphics,
            "amgraphicssegment" => Self::AssemblyGraphics,
            _ => Self::family(&format!("{name}Type")),
        }
    }
}

pub(super) struct Registry(HashMap<Id, Segment>);

impl Registry {
    // read just the index, without allocating the cross-document object and node graphs
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let mut entries = HashMap::new();
        for _ in 0..r.count()? {
            check_budget()?;
            text(&mut r)?;
            let id = r.id()?;
            r.take(20)?;
            let objects = r.count()?;
            r.take(24)?;
            let segment = Segment::family(&text(&mut r)?);
            ensure!(
                entries.insert(id, segment).is_none(),
                "duplicate RSe segment"
            );
            r.take(20)?;
            if objects > 0 {
                // the last object ends with one more than the number of 22-byte nodes
                let items = r.take(objects.checked_mul(49).ok_or(Refusal::LimitExceeded)?)?;
                let nodes = Reader::new(&items[items.len() - 4..])
                    .count()?
                    .saturating_sub(1);
                r.take(nodes.checked_mul(22).ok_or(Refusal::LimitExceeded)?)?;
            }
        }
        Ok(Self(entries))
    }

    pub fn format(&self) -> Option<Format> {
        let mut formats = self.0.values().filter_map(|s| s.format());
        let first = formats.next()?;
        formats.all(|f| f == first).then_some(first)
    }

    pub fn take(&mut self, id: Id) -> Result<Segment> {
        self.0
            .remove(&id)
            .ok_or_else(|| eyre!("unregistered or repeated RSe segment"))
    }

    pub fn finish(self) -> Result<()> {
        ensure!(self.0.is_empty(), "missing registered RSe segment");
        Ok(())
    }
}
