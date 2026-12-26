//! Puts a graph into a part file

use color_eyre::eyre::Result;

use crate::{
    bytes::Writer,
    class,
    design::{self, BODY_KEY, NAMING},
    graph::Graph,
    links::Links,
    package::{self, Draft, Foreign, Identity, Kind},
    records::Arena,
    solid::Prism,
};

const BREP_NAME: &str = "PmBRepSegment";

/// What Inventor stores for every part and this trial does not, since public notes do not tell enough of it
pub const MISSING: &[&str] = &[
    "PmAppSegmentType: styles, settings and the browser",
    "PmGRxSegmentType: display data and the links from it to faces and edges",
    "PmBRxSegmentType: browser and representations",
    "PmResultSegmentType: the results that each feature keeps",
    "FWxDesignViewManagerType and NotebookSegmentType",
    "name tables of the design segment, the naming tags on edges of the solid, and its history of states",
    "sections 5 and 6 of the metadata, the revision table, and the objects and nodes of the registry",
];

/// Writes a part with its history and its solid
pub fn write(graph: &Graph, identity: Identity, name: &str) -> Result<Vec<u8>> {
    let solid = Prism::of(graph)?;
    let design = design::write(graph, identity.document, BREP_NAME);

    let mut arena = Arena::default();
    let (kernel, link) = (
        arena.reserve(class::KERNEL),
        arena.reserve(class::KERNEL_LINK),
    );
    arena.set(kernel, design::carrier(kernel, &solid.stream(BODY_KEY)));
    let mut w = Writer::default();
    w.u32(0)
        .u16(LINK_ID)
        .u32(design.body_source)
        .u8(0)
        .u32(kernel.stored())
        .i32(BODY_KEY)
        .u32(NAMING);
    arena.set(link, w);

    let drafts = vec![
        Draft {
            name: "PmDCSegment",
            kind: "PmDcSegmentType",
            token: "design",
            records: design.records,
            foreign: Some(Foreign {
                segment: 1,
                record: LINK_ID,
            }),
        },
        Draft {
            name: BREP_NAME,
            kind: "PmBrepSegmentType",
            token: "brep",
            records: arena.finish(),
            foreign: None,
        },
    ];
    package::write(Kind::Part, identity, name, &Links::default(), drafts)
}

/// Number of the record that ties the body of the design to the solid
const LINK_ID: u16 = 2;
