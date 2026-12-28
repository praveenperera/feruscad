//! Schema 12 document links and saved graphics transforms

use super::{Reader, basename, text};
use crate::{Inventory, Outcome, Refusal, Transfer};
use eyre::{Result, ensure, eyre};
use feruscad_kernel::{Affine, Placement, check_budget, v3};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU128,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DocumentId(NonZeroU128);

impl DocumentId {
    pub fn from_bytes(bytes: [u8; 16]) -> Option<Self> {
        NonZeroU128::new(u128::from_le_bytes(bytes)).map(Self)
    }

    pub fn verify(self, actual: Option<Self>, name: &str) -> Result<()> {
        let actual =
            actual.ok_or_else(|| eyre!("missing document ID for supplied member {name}"))?;
        ensure!(
            actual == self,
            "document ID mismatch for supplied member {name}"
        );
        Ok(())
    }
}

pub(super) struct Occurrence {
    pub label: String,
    pub member: String,
    pub document_id: Option<DocumentId>,
    pub local: Placement,
}

#[derive(Clone, Copy)]
pub(super) struct BodyDescriptor {
    pub kind: u8,
    pub carrier: u32,
    pub key: i32,
}

pub(super) struct LinkTarget {
    pub member: String,
    document_id: Option<DocumentId>,
}

fn placement(one: u16, zero: u16, data: &[u8]) -> Result<Placement> {
    let mut r = Reader::new(data);
    let mut rows = [[0.; 4]; 4];
    for (i, value) in rows.iter_mut().flatten().enumerate() {
        let bit = 1 << i;
        *value = match (one & bit != 0, zero & bit != 0) {
            (true, false) => 1.,
            (false, true) => 0.,
            (true, true) => -1.,
            (false, false) => f64::from_le_bytes(r.array()?),
        };
    }
    let [a, b, c, last] = rows;
    ensure!(last == [0., 0., 0., 1.], "non-affine placement");
    let col = |i: usize| v3(a[i], b[i], c[i]);
    Ok(Placement::new(Affine {
        x: col(0),
        y: col(1),
        z: col(2),
        origin: col(3) * 10.,
    })?)
}

fn placements(data: &[u8]) -> Result<HashMap<u32, Placement>> {
    let mut places = HashMap::new();
    let mut last_end = 0;
    // masks omit constants in a row-major homogeneous matrix. Require the full GRx trailer
    for (i, w) in data.windows(5).enumerate() {
        if i.is_multiple_of(65536) {
            check_budget()?;
        }
        if w[0] != 1 {
            continue;
        }
        let one = u16::from_le_bytes([w[1], w[2]]);
        let zero = u16::from_le_bytes([w[3], w[4]]);
        let start = i + 5;
        let end = start + (!(one | zero)).count_ones() as usize * 8;
        let Some(trailer) = data.get(end..end + 30) else {
            continue;
        };
        if trailer[..2] != [0, 7] || trailer[6..16] != *b"\x03\0\0\0G\0R\0x\0" {
            continue;
        }
        ensure!(i >= last_end, "overlapping placement records");
        last_end = end + 30;
        let mut r = Reader::new(&trailer[2..]);
        let id = r.u32()?;
        r.take(10)?;
        ensure!(
            r.u16()? == 1 && r.u32()? == id && r.u32()? == 0 && r.u32()? == id,
            "inconsistent placement {id}"
        );
        ensure!(places.len() < 16384, Refusal::LimitExceeded);
        let local = placement(one, zero, &data[start..end])?;
        ensure!(
            places.insert(id, local).is_none(),
            "duplicate placement {id}"
        );
    }
    Ok(places)
}

pub(super) fn parse_descriptor(payload: &[u8]) -> Result<BodyDescriptor> {
    let mut r = Reader::new(payload);
    r.take(10)?;
    let kind = r.u8()?;
    let carrier = r.u32()? & 0x7fff_ffff;
    let key = i32::from_le_bytes(r.array()?);
    r.u32()?;
    r.finish()?;
    Ok(BodyDescriptor { kind, carrier, key })
}

pub(super) fn check_member_id(
    seen: &mut HashMap<String, DocumentId>,
    member: &str,
    document_id: Option<DocumentId>,
) -> Result<()> {
    if let Some(id) = document_id {
        if let Some(previous) = seen.get(member) {
            ensure!(
                *previous == id,
                "ambiguous assembly member {member}: referenced with different document IDs"
            );
        } else {
            seen.insert(member.to_owned(), id);
        }
    }
    Ok(())
}

pub(super) fn targets(r: &mut Reader<'_>) -> Result<HashMap<u32, LinkTarget>> {
    let schema = r.u16()?;
    ensure!(
        schema == 12,
        "unsupported UFRxDoc schema {schema}. Only schema 12 is supported. Inventor 2022 and later assemblies with schema 15 are not supported yet."
    );
    ensure!(r.u16()? == 24, "expected 24 UFRxDoc schema 12 sections");
    r.take(80)?;
    text(r)?;
    r.take(68)?;
    text(r)?;
    r.take(2)?;
    ensure!(r.take(12)? == [0; 12], "unsupported levels of detail");
    text(r)?;
    r.take(58)?;
    let n = r.count()?;
    text(r)?;
    r.take(4)?;
    ensure!(n <= 16384, Refusal::LimitExceeded);
    let mut targets = HashMap::new();
    let mut seen_ids = HashMap::new();
    for _ in 0..n {
        let path = text(r)?;
        let member = basename(&path).to_ascii_lowercase();
        ensure!(
            super::extension(&member).is_some()
                && member.len() <= 255
                && !member.chars().any(char::is_control),
            "invalid assembly member"
        );
        r.take(4)?;
        text(r)?;
        r.take(2)?;
        text(r)?;
        r.take(8)?;
        // schema 12 FileRef stores the stable RSeDb document ID first, in stored
        // byte order. The second ID names a save and can change after an edit
        let document_id = DocumentId::from_bytes(r.array()?);
        let revision = r.id()?;
        ensure!(
            document_id.is_some() || revision.0 == [0; 16],
            "assembly member {member} has a revision but no document ID"
        );
        let index = r.u32()?;
        let _occurrences = r.u32()?;
        let _version = r.u32()?;
        let flags = r.u32()?;
        if flags & 0x20 != 0 {
            // part or assembly family member carries a family-table row name and key
            text(r)?;
            r.u32()?;
        }
        check_member_id(&mut seen_ids, &member, document_id)?;
        ensure!(
            targets
                .insert(
                    index,
                    LinkTarget {
                        member,
                        document_id,
                    },
                )
                .is_none(),
            "duplicate member index"
        );
    }
    r.take(6)?;
    Ok(targets)
}

pub(super) fn read(
    links: &[u8],
    graphics: &[u8],
    suppressed: &HashSet<u32>,
    inv: &mut Inventory,
) -> Result<Vec<Occurrence>> {
    let mut r = Reader::new(links);
    let targets = targets(&mut r)?;
    let mut used = HashSet::new();
    let mut places = placements(graphics)?;
    let mut members = vec![];
    let count = r.count()?;
    ensure!(count > 0, "assembly has no component occurrences");
    ensure!(count <= 16384, Refusal::LimitExceeded);
    for _ in 0..count {
        r.take(4)?;
        let target = r.u32()?;
        used.insert(target);
        let id = r.u32()?;
        r.take(8)?;
        let name = text(&mut r)?;
        ensure!(
            !name.contains(['/', '\\']) && !name.chars().any(char::is_control),
            "invalid occurrence name"
        );
        r.take(76)?;
        let repeated = text(&mut r)?;
        r.take(27)?;
        let link = targets
            .get(&target)
            .ok_or_else(|| eyre!("unknown target {target}"))?;
        let member = &link.member;
        let repeated = basename(&repeated);
        let stem = member.rsplit_once('.').map(|(s, _)| s);
        ensure!(
            repeated.is_empty()
                || repeated.eq_ignore_ascii_case(member)
                || stem.is_some_and(|s| repeated.eq_ignore_ascii_case(s)),
            "conflicting member for occurrence {id}"
        );
        let display = if name.trim().is_empty() {
            member
        } else {
            &name
        };
        let label = format!("{display}[{id}]");
        if suppressed.contains(&id) {
            places.remove(&id);
            inv.transfers.push(
                Transfer::imported(
                    &label,
                    "occurrence",
                    Outcome::Unsupported,
                    "inventor_suppressed_occurrence",
                )
                .detail(format!(
                    "Omitted suppressed component occurrence {label} ({member})."
                )),
            );
            continue;
        }
        let local = places
            .remove(&id)
            .ok_or_else(|| eyre!("missing or suppressed placement {id} for {member}"))?;
        members.push(Occurrence {
            label,
            member: member.clone(),
            document_id: link.document_id,
            local,
        });
    }
    ensure!(
        used.len() == targets.len(),
        "unused or suppressed assembly member"
    );
    ensure!(places.is_empty(), "unlinked assembly placement");
    ensure!(
        !members.is_empty(),
        "all assembly occurrences are suppressed"
    );
    Ok(members)
}
