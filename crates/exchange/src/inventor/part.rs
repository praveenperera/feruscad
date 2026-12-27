//! One fixed ShapeManager body and its Inventor part records
use super::{
    browser, class, design, display,
    kernel::Kernel,
    package::{self, Draft, Identity, Kind},
    records::{Arena, Foreign, record_head},
    results,
};
use eyre::Result;

pub const NAMING: u32 = 43;
pub const BODY_KEY: i32 = 1;

pub fn write(kernel: Kernel, name: &str, subject: &str) -> Result<Vec<u8>> {
    let identity = Identity::named(name);
    let mut arena = Arena::default();
    let [stream, link] = [class::KERNEL, class::KERNEL_LINK].map(|id| arena.reserve(id));
    let body = Foreign {
        segment: 1,
        record: link.number(),
        class: class::KERNEL_LINK,
        holder: class::BODY,
    };
    let design = design::write(identity.document, "PmBRepSegment", body);
    let mut w = record_head(stream);
    // a fixed body has no previous kernel state
    w.u32(0)
        .u32(NAMING)
        .put(&kernel.stream)
        .u32(stream.stored())
        .u8(1)
        .i32(-1)
        .u8(0)
        .u32(0)
        .u32(u32::MAX);
    arena.set(stream, w);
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
            browser::write(&design.shown, 2),
        ),
        draft(
            "PmResultSegment",
            "PmResultSegmentType",
            "results",
            results::write(kernel.bounds),
        ),
    ];
    package::write(Kind::Part, identity, name, subject, drafts)
}
