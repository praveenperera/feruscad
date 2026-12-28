//! One ShapeManager body and its Inventor part records
use super::{
    browser,
    bytes::Writer,
    class, design, display,
    graph::Graph,
    kernel,
    kernel::Kernel,
    package::{self, Draft, Identity, Kind},
    records::{Arena, Foreign, record_head},
    records::{LIST, MAP, Ref, refs},
    results,
};
use eyre::Result;
use sha2::{Digest, Sha256};
use std::ops::RangeInclusive;

pub const NAMING: u32 = 43;
pub const BODY_KEY: i32 = 1;

pub fn write(kernel: Kernel, name: &str, subject: &str) -> Result<Vec<u8>> {
    assemble(&Graph::default(), name, subject, |_| Ok(kernel))
}

pub fn assemble(
    graph: &Graph,
    name: &str,
    subject: &str,
    encode: impl FnOnce(&kernel::Sources) -> Result<Kernel>,
) -> Result<Vec<u8>> {
    let mut identity = Identity::named(name);
    let mut arena = Arena::default();
    let [stream, link] = [class::KERNEL, class::KERNEL_LINK].map(|id| arena.reserve(id));
    let body = Foreign {
        segment: 1,
        record: link.number(),
        class: class::KERNEL_LINK,
        holder: class::BODY,
    };
    let design = design::write(graph, identity.document, "PmBRepSegment", body)?;
    let kernel = encode(&design.sources)?;
    if !graph.features.is_empty() {
        // edits keep the document id but change the revision even if two
        // different equations happen to produce the same geometry
        let mut hash = Sha256::new();
        hash.update(&kernel.stream);
        for (class, record) in &design.drawn.records {
            hash.update(class.0);
            hash.update((record.len() as u64).to_le_bytes());
            hash.update(record);
        }
        identity.revision.0.copy_from_slice(&hash.finalize()[..16]);
    }
    let state = (!graph.features.is_empty()).then(|| {
        let end = 2 + graph.features.len() as i32;
        (
            end,
            history(&mut arena, stream, link, &(2..=end), graph.fixed_base),
        )
    });
    arena.set(stream, design::carrier(stream, &kernel.stream, state));
    let mut w = record_head(link);
    w.u32(design.body_source)
        .u8(0)
        .u32(stream.stored())
        .i32(BODY_KEY)
        .u32(NAMING);
    arena.set(link, w);
    let draft = |name, kind, token, drawn| Draft {
        name,
        kind,
        token,
        drawn,
    };
    let drafts = vec![
        draft(
            "PmGraphicsSegment",
            "PmGRxSegmentType",
            "graphics",
            display::graphics(&kernel),
        ),
        draft("PmBRepSegment", "PmBrepSegmentType", "brep", arena.finish()),
        draft("PmDCSegment", "PmDcSegmentType", "design", design.drawn),
        draft("PmAppSegment", "PmAppSegmentType", "app", display::app()),
        draft(
            "DesignViewSegment",
            "FWxDesignViewManagerType",
            "views",
            display::views(),
        ),
        draft(
            "PmBrowserSegment",
            "PmBRxSegmentType",
            "browser",
            browser::write(graph, &design.shown, 2),
        ),
        draft(
            "PmResultSegment",
            "PmResultSegmentType",
            "results",
            results::write(graph, kernel.bounds, &design.shown),
        ),
    ];
    package::write(Kind::Part, identity, name, subject, drafts)
}

/// The records that list the states of the solid. The control part also notes for some joins and fillets which edges they
/// changed. Nobody has explained those notes, so they are left out
fn history(
    arena: &mut Arena,
    stream: Ref,
    link: Ref,
    states: &RangeInclusive<i32>,
    fixed_base: bool,
) -> Ref {
    // the state that the solid is in has no number of its own here
    const CURRENT: i32 = -1;
    let (start, end) = (*states.start(), *states.end());
    let history = arena.reserve(class::HISTORY);
    let older: Vec<_> = (start..end)
        .map(|state| (state, arena.reserve(class::STATE)))
        .collect();
    let current = arena.reserve(class::STATE);
    let born = older
        .get(usize::from(!fixed_base))
        .map_or(current, |state| state.1);
    let body = arena.reserve(class::NEW_BODY);

    let mut w = record_head(history);
    w.u32(0).u32(stream.stored());
    w.u16(LIST).u16(0x3000).len(older.len());
    w.len(older.len()).u32(0);
    for (state, _) in &older {
        w.i32(*state);
    }
    w.u16(MAP).u16(0x3000).len(older.len()).u32(0).u32(0);
    for (state, record) in &older {
        w.i32(*state).u32(record.number());
    }
    w.u32(current.number());
    arena.set(history, w);

    for (state, record) in older.into_iter().chain([(CURRENT, current)]) {
        let mut w = Writer::default();
        w.u32(history.stored()).i32(state);
        if record == born {
            w.u16(LIST).u16(0x3000).u32(1).u32(1).u32(0);
            w.u32(body.number());
        } else {
            refs(&mut w, LIST, &[]);
        }
        arena.set(record, w);
    }
    let mut w = Writer::default();
    w.u32(history.stored()).u32(born.number()).u32(0);
    w.u32(link.stored()).u32(0).i32(-1);
    w.u32(stream.stored()).i32(BODY_KEY);
    arena.set(body, w);
    history
}
