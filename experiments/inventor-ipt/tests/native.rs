//! Writes files and reads them back with the codecs that also read real Inventor files

use std::f64::consts::PI;

use inventor_ipt::{
    assembly::{self, Assembly, Axis, Constraint, Face, Fit, Occurrence, OccurrenceId},
    class,
    document::{Container, Segment},
    edit,
    graph::{Graph, LineId, Parameter, Plate, PointId, Relation, Sketch},
    links::Target,
    package::Identity,
    part,
    rse::Packing,
    solid::Prism,
};

fn identity() -> Identity {
    Identity::named("plate")
}

fn target() -> Target {
    Target {
        path: "plate.ipt".into(),
        identity: identity(),
    }
}

fn written(plate: &Plate) -> Vec<u8> {
    part::write(&plate.graph().unwrap(), identity(), "plate").unwrap()
}

fn records(file: &[u8], kind: &str) -> Vec<(inventor_ipt::bytes::Id, Vec<u8>)> {
    let segments = Container::read(file).unwrap().segments().unwrap();
    let segment = segments.into_iter().find(|it| it.kind == kind).unwrap();
    let records = segment.bulk.records.into_iter();
    records.map(|record| (record.id, record.payload)).collect()
}

#[test]
fn the_plate_has_the_volume_of_the_drawing() {
    let volume = |plate: &Plate| Prism::of(&plate.graph().unwrap()).unwrap().volume();
    let expected = |w: f64, d: f64, t: f64, hole: f64, round: f64| {
        (w * d - PI * (hole / 2.0).powi(2) - (4.0 - PI) * round * round) * t
    };
    assert!((volume(&Plate::default()) - 27764.8142105).abs() < 1e-6);
    let other = Plate {
        width: 80.0,
        depth: 50.0,
        thickness: 8.0,
        hole: [25.0, 30.0],
        diameter: 6.0,
        round: 5.0,
    };
    assert!((volume(&other) - expected(80.0, 50.0, 8.0, 6.0, 5.0)).abs() < 1e-6);
}

#[test]
fn a_part_reads_back_with_its_parameters_and_history() {
    let file = written(&Plate::default());
    for (name, mm) in [
        ("Width", 60.0),
        ("Depth", 40.0),
        ("Thickness", 12.0),
        ("HoleX", 30.0),
        ("HoleY", 20.0),
        ("HoleDiameter", 10.0),
        ("FilletRadius", 3.0),
    ] {
        assert!(
            (edit::length(&file, name).unwrap() - mm).abs() < 1e-12,
            "{name}"
        );
    }
    let count = |id| {
        let design = records(&file, "PmDcSegmentType");
        design.iter().filter(|(class, _)| *class == id).count()
    };
    let counted = [class::SKETCH, class::FEATURE, class::LINE, class::DISTANCE].map(count);
    assert_eq!(counted, [2, 3, 4, 2]);
    assert_eq!(records(&file, "PmBrepSegmentType").len(), 2);
    assert!(edit::length(&file, "Height").is_err());
}

#[test]
fn an_edit_changes_two_records_and_nothing_else() {
    let before = written(&Plate::default());
    let after = edit::set_length(&before, "Thickness", 15.5).unwrap();
    assert!((edit::length(&after, "Thickness").unwrap() - 15.5).abs() < 1e-12);
    assert!((edit::length(&after, "Width").unwrap() - 60.0).abs() < 1e-12);
    let [old, new] = [&before, &after].map(|file| records(file, "PmDcSegmentType"));
    assert_eq!(old.len(), new.len());
    let changed: Vec<_> = old
        .iter()
        .zip(&new)
        .filter(|(old, new)| old != new)
        .map(|(old, _)| old.0)
        .collect();
    assert_eq!(changed, [class::NUMBER, class::PARAMETER]);
    let [old, new] = [&before, &after].map(|file| records(file, "PmBrepSegmentType"));
    assert_eq!(old, new);
}

#[test]
fn an_assembly_names_the_part_by_the_identifiers_the_part_gives_itself() {
    let plate = Plate::default();
    let part = written(&plate);
    let stack = assembly::stack(&plate, target()).unwrap();
    let stack = stack.write(Identity::named("stack"), "stack").unwrap();

    let part = Container::read(&part).unwrap();
    let document = &part.stream("/RSeStorage/V1/RSeDb").unwrap()[..16];
    let revision = part.registry().unwrap().entries[0].revision.0;
    let container = Container::read(&stack).unwrap();
    let links = container.stream("/UFRxDoc").unwrap();
    let both = [document, &revision].concat();
    assert_eq!(
        links.windows(32).filter(|window| *window == both).count(),
        1
    );

    // the second plate sits 12 mm up, which is 1.2 cm in the only explicit cell of its matrix
    let placements = records(&stack, "AmGRxSegmentType");
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0].1[15..19], [0x21, 0x84, 0xde, 0x7b]);
    assert_eq!(placements[1].1[15..19], [0x21, 0x84, 0xde, 0x73]);
    assert_eq!(placements[1].1[19..27], 1.2_f64.to_le_bytes());

    let design = records(&stack, "AmDcSegmentType");
    let kinds: Vec<_> = design
        .iter()
        .filter(|(id, _)| *id == class::CONSTRAINT)
        .map(|(_, it)| it[30])
        .collect();
    assert_eq!(kinds, [1, 2, 2]);
}

#[test]
fn contradictions_are_refused_before_anything_is_written() {
    let sketch = Sketch {
        name: "Sketch1".into(),
        z: 0.0,
        points: vec![[0.0, 0.0], [10.0, 1.0]],
        lines: vec![(PointId(0), PointId(1))],
        relations: vec![Relation::Horizontal(LineId(0))],
    };
    assert!(Graph::new(Vec::<Parameter>::new(), vec![sketch], vec![]).is_err());

    let occurrence = |z| Occurrence {
        name: "plate".into(),
        target: 0,
        origin: [0.0, 0.0, z],
        grounded: false,
    };
    let face = |of, outward, at| Face {
        of: OccurrenceId(of),
        axis: Axis::Z,
        outward,
        at,
    };
    let mate = Constraint {
        fit: Fit::Mate,
        faces: [face(0, true, 12.0), face(1, false, 0.0)],
    };
    let at = |z| {
        Assembly::new(
            vec![target()],
            vec![occurrence(0.0), occurrence(z)],
            vec![mate],
        )
    };
    assert!(at(12.0).is_ok());
    assert!(at(11.0).is_err());
}

#[test]
fn a_damaged_file_is_refused() {
    let file = written(&Plate::default());
    assert!(Container::read(&file[..300]).is_err());
    let mut container = Container::read(&file).unwrap();
    let registry = container
        .items
        .iter_mut()
        .find(|item| item.path == "/RSeStorage/RSeSegInfo");
    registry.unwrap().content.as_mut().unwrap().truncate(40);
    assert!(container.segments().is_err());
}

#[test]
fn property_sets_go_by_the_names_that_real_files_use() {
    let container = Container::read(&written(&Plate::default())).unwrap();
    for name in [
        "PypkizqiUjudbposAayal4qdGf",
        "Qm0qv30hP3udrkgvAaitm1o20d",
        "Qz4dgm1gRjudbpksAayal4qdGf",
    ] {
        assert!(
            container.stream(&format!("/\u{5}{name}")).is_some(),
            "{name}"
        );
    }
}

#[test]
fn a_file_of_a_newer_release_keeps_its_zstandard_bodies() {
    let old = Container::read(&written(&Plate::default())).unwrap();
    let is_design = |it: &Segment| it.kind == "PmDcSegmentType";
    let mut design = old.segments().unwrap().into_iter().find(is_design).unwrap();
    design.meta.packing = Packing::Zstd;
    design.bulk.packing = Packing::Zstd;
    let new = old.clone().with_segment(&design);
    let packed = new
        .stream(&format!("/RSeStorage/B{}", design.token))
        .unwrap();
    // the method byte, then the magic number of a Zstandard frame
    assert_eq!(packed[17..22], [2, 0x28, 0xb5, 0x2f, 0xfd]);
    let again = Container::read(&new.write().unwrap()).unwrap();
    let again = again
        .segments()
        .unwrap()
        .into_iter()
        .find(is_design)
        .unwrap();
    assert_eq!(
        (again.meta, again.bulk),
        (design.meta.clone(), design.bulk.clone())
    );
    assert_eq!(design.bulk.records.len(), 131);
}
