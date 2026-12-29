//! The same damaged boundary in a transmission and a saved SOLIDWORKS partition

use feruscad_exchange::{Exchange, Inputs, Limits, Outcome, Policy, Refusal, Selection, Target};
use feruscad_files::{
    FileUnit, ParasolidAssembly, ParasolidName, ParasolidSchema, StepRepair, read_parasolid,
    read_stl, write_parasolid_xb,
};
use feruscad_kernel::{BoxPosition, ORIGIN, Placement, RoundOptions, block, cylinder, v3};

fn inverted_cap() -> Vec<u8> {
    let pin = cylinder(5., 10., RoundOptions::default())
        .unwrap()
        .painted();
    let spacer = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted();
    let group = ParasolidAssembly::Group {
        name: ParasolidName::new("pair").unwrap(),
        children: vec![
            (
                Placement::STILL,
                ParasolidAssembly::part("pin", &pin).unwrap(),
            ),
            (
                Placement::shift(v3(20., 0., 0.)).unwrap(),
                ParasolidAssembly::part("spacer", &spacer).unwrap(),
            ),
        ],
    };
    let mut data = write_parasolid_xb(&group, ParasolidSchema::V13006)
        .unwrap()
        .data;
    let clean = read_parasolid(&data).unwrap();
    assert_eq!(clean.bodies.len(), 2);
    assert!(clean.bodies.iter().all(|b| b.repair == StepRepair::None));

    // a circular edge has two single-fin loops (record 17). Give both
    // sides the same direction without changing any coordinates
    let i = data
        .windows(46)
        .position(|pair| {
            pair[..2] == [0, 17]
                && pair[23..25] == [0, 17]
                && pair[2..4] == pair[8..10]
                && pair[25..27] == pair[31..33]
                && pair[22] == b'+'
                && pair[45] == b'-'
        })
        .expect("a pair of opposite ring fins");
    data[i + 22] = b'-';
    let model = read_parasolid(&data).unwrap();
    assert_eq!(model.bodies.len(), 2, "{:?}", model.report);
    assert_eq!(model.bodies[0].repair, StepRepair::SewnAndReoriented);
    assert_eq!(model.bodies[1].repair, StepRepair::None);
    data
}

fn check_policy(bytes: &[u8]) {
    let session = Exchange::open(Inputs::new("pair", bytes), Limits::default()).unwrap();
    let [pin, spacer] = session.inspect().items.as_slice() else {
        panic!("expected both bodies")
    };
    let select = |id: &str| session.select(Selection::Subset(vec![id.into()])).unwrap();
    for selected in [
        session.select(Selection::Whole).unwrap(),
        select(&pin.occurrences[0]),
    ] {
        assert!(matches!(
            session.plan(selected, Target::Step, Policy::Standard),
            Err(Refusal::RepairRequired)
        ));
    }
    let mut bytes = Vec::new();
    session
        .plan(select(&spacer.id), Target::StlBinary, Policy::Standard)
        .unwrap()
        .execute(&mut bytes, |_| {})
        .unwrap();
    assert_eq!(read_stl(&bytes, FileUnit::Millimeter).unwrap().volume(), 6.);

    bytes.clear();
    let plan = session
        .plan(select(&pin.id), Target::StlBinary, Policy::AllowRepairs)
        .unwrap();
    let done = plan.execute(&mut bytes, |_| {}).unwrap();
    let fixes: Vec<_> = done
        .report()
        .transfers()
        .iter()
        .filter(|t| t.outcome == Outcome::Fixed)
        .map(|t| (t.item.as_str(), t.property, t.reason))
        .collect();
    assert_eq!(
        fixes,
        [
            (pin.id.as_str(), "boundary", "edges_sewn"),
            (pin.id.as_str(), "boundary", "outlines_reoriented"),
        ]
    );
    let volume = read_stl(&bytes, FileUnit::Millimeter).unwrap().volume();
    assert!(
        (volume - 250. * std::f64::consts::PI).abs() < 10.,
        "{volume}"
    );
}

#[test]
fn parasolid_requires_permission_for_the_inverted_cap_only() {
    check_policy(&inverted_cap());
}

#[cfg(feature = "solidworks")]
#[test]
fn solidworks_requires_permission_for_the_same_partition_repair() {
    use cfb::{CompoundFile, Version};
    use std::io::{Cursor, Write};

    let mut part = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    part.create_storage("Contents").unwrap();
    part.create_stream("Contents/Config-0-Partition")
        .unwrap()
        .write_all(&inverted_cap())
        .unwrap();
    part.flush().unwrap();
    check_policy(&part.into_inner().into_inner());
}
