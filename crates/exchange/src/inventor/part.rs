//! One ShapeManager body and its Inventor part records
use super::{
    browser,
    bytes::Writer,
    class, design, display,
    graph::Graph,
    kernel,
    kernel::Kernel,
    links::Links,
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
    assemble(
        &Graph::default(),
        name,
        subject,
        |_| Ok(kernel),
        |_, _| Identity::named(name),
    )
}

pub fn fixed(kernel: Kernel, model: &str, name: &str, subject: &str) -> Result<Vec<u8>> {
    assemble(
        &Graph::default(),
        name,
        subject,
        |_| Ok(kernel),
        |kernel, design| part_identity(model, name, kernel, design),
    )
}

pub fn editable(
    graph: &Graph,
    model: &str,
    name: &str,
    encode: impl FnOnce(&kernel::Sources) -> Result<Kernel>,
) -> Result<Vec<u8>> {
    assemble(
        graph,
        name,
        "FerusCAD feature history",
        encode,
        |kernel, design| part_identity(model, name, kernel, design),
    )
}

fn part_identity(model: &str, name: &str, kernel: &Kernel, design: &design::Design) -> Identity {
    // keep the document id stable across size edits of the same model and part
    let mut doc = Sha256::new();
    for field in [
        b"feruscad:inventor:document".as_slice(),
        model.as_bytes(),
        name.as_bytes(),
    ] {
        doc.update((field.len() as u64).to_le_bytes());
        doc.update(field);
    }
    // include equations and solid stream so every edit gets a fresh revision id
    let mut rev = Sha256::new();
    for field in [
        b"feruscad:inventor:revision".as_slice(),
        model.as_bytes(),
        name.as_bytes(),
        &kernel.stream,
    ] {
        rev.update((field.len() as u64).to_le_bytes());
        rev.update(field);
    }
    for (class, record) in design.records() {
        rev.update(class.0);
        rev.update((record.len() as u64).to_le_bytes());
        rev.update(record);
    }
    Identity::for_part(doc.finalize().into(), rev.finalize().into())
}

fn assemble(
    graph: &Graph,
    name: &str,
    subject: &str,
    encode: impl FnOnce(&kernel::Sources) -> Result<Kernel>,
    identify: impl FnOnce(&Kernel, &design::Design) -> Identity,
) -> Result<Vec<u8>> {
    let mut arena = Arena::default();
    let [stream, link] = [class::KERNEL, class::KERNEL_LINK].map(|id| arena.reserve(id));
    let body = Foreign {
        segment: 1,
        record: link.number(),
        class: class::KERNEL_LINK,
        holder: class::BODY,
    };
    let design = design::write(graph, "PmBRepSegment", body)?;
    let kernel = encode(&design.sources)?;
    let identity = identify(&kernel, &design);
    let state = (!graph.features.is_empty()).then(|| {
        let end = 2 + graph.features.len() as i32 + i32::from(graph.has_base());
        (end, history(&mut arena, stream, link, &(2..=end)))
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
    let browser = browser::write(graph, &design.shown, 2);
    let results = results::write(graph, kernel.bounds, &design.shown);
    let drafts = vec![
        draft(
            "PmGraphicsSegment",
            "PmGRxSegmentType",
            "graphics",
            display::graphics(&kernel),
        ),
        draft("PmBRepSegment", "PmBrepSegmentType", "brep", arena.finish()),
        draft(
            "PmDCSegment",
            "PmDcSegmentType",
            "design",
            design.finish(identity.document),
        ),
        draft("PmAppSegment", "PmAppSegmentType", "app", display::app()),
        draft(
            "DesignViewSegment",
            "FWxDesignViewManagerType",
            "views",
            display::views(),
        ),
        draft("PmBrowserSegment", "PmBRxSegmentType", "browser", browser),
        draft("PmResultSegment", "PmResultSegmentType", "results", results),
    ];
    package::write(
        Kind::Part,
        identity,
        name,
        subject,
        &Links::default(),
        drafts,
    )
}

/// The records that list the states of the solid. The control part also notes for some joins and fillets which edges they
/// changed. Nobody has explained those notes, so they are left out
fn history(arena: &mut Arena, stream: Ref, link: Ref, states: &RangeInclusive<i32>) -> Ref {
    // the state that the solid is in has no number of its own here
    const CURRENT: i32 = -1;
    let (start, end) = (*states.start(), *states.end());
    let history = arena.reserve(class::HISTORY);
    let older: Vec<_> = (start..end)
        .map(|state| (state, arena.reserve(class::STATE)))
        .collect();
    let current = arena.reserve(class::STATE);
    let born = older.get(1).map_or(current, |state| state.1);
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
