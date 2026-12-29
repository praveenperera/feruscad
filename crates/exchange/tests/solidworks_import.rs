//! Portable SOLIDWORKS import and offline evidence
#![cfg(feature = "solidworks")]

use cfb::{CompoundFile, Version};
use feruscad_exchange::{
    Exchange, ExchangeError, Format, Input, Inputs, Limits, Origin, Outcome, Policy, Refusal,
    Selection, Session, Target, solidworks_format, solidworks_members, solidworks_members_within,
    write_solidworks, write_solidworks_fixed,
};
use feruscad_files::{
    FileUnit, ParasolidAssembly, ParasolidName, ParasolidSchema,
    parametric::{
        FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelParts, Parameters,
        ParametricModel, PlannedLoop, PlannedPart, PlannedPlane, PlannedPoint, PlannedRule,
        PlannedSketch, StepOrigin,
    },
    read_parasolid, read_stl, write_parasolid_xb,
};
use feruscad_kernel::{
    BoxPosition, Budget, Limit, ORIGIN, Placement, PlaneName, RoundOptions, Surface, block,
    cylinder, v2, v3,
};
use flate2::{Compression, write::ZlibEncoder};
use std::{
    io::{Cursor, Read, Write},
    sync::{Arc, atomic::AtomicBool},
};

const PARTITION: &str = "Contents/Config-0-Partition";
const TREE: &str = "swXmlContents/COMPINSTANCETREE";
const STILL: &str = "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1";

fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("Contents").unwrap();
    file.create_storage("swXmlContents").unwrap();
    for (name, bytes) in streams {
        file.create_stream(name).unwrap().write_all(bytes).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn stream(bytes: &[u8], path: &str) -> Vec<u8> {
    let mut file = CompoundFile::open_strict(Cursor::new(bytes)).unwrap();
    let mut data = vec![];
    file.open_stream(path)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    data
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut writer = ZlibEncoder::new(vec![], Compression::default());
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

fn editable() -> Vec<u8> {
    let key = |s: &str| s.parse::<Key>().unwrap();
    let points = [
        ("a", 0., 0.),
        ("b", 20., 0.),
        ("c", 20., 16.),
        ("d", 0., 16.),
    ];
    let sketch = PlannedSketch::new(
        points
            .map(|(name, x, y)| PlannedPoint {
                name: key(name),
                near: v2(x, y),
            })
            .to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: Formula::mm(0.),
                y: Formula::mm(0.),
            },
            PlannedRule::Horizontal {
                a: key("a"),
                b: key("b"),
            },
            PlannedRule::Horizontal {
                a: key("c"),
                b: key("d"),
            },
            PlannedRule::Vertical {
                a: key("b"),
                b: key("c"),
            },
            PlannedRule::Vertical {
                a: key("a"),
                b: key("d"),
            },
            PlannedRule::Distance {
                a: key("a"),
                b: key("b"),
                length: Formula::mm(20.),
            },
            PlannedRule::Distance {
                a: key("a"),
                b: key("d"),
                length: Formula::mm(16.),
            },
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap();
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![(key("height"), Formula::mm(10.))]).unwrap(),
            parts: vec![PlannedPart::single(
                key("plate"),
                FirstFeature {
                    name: key("base"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch,
                        height: Formula::of(&key("height")),
                        origin: StepOrigin::Authored,
                    },
                },
                vec![],
            )],
            ..Default::default()
        },
    )
    .unwrap();
    write_solidworks(
        &model.rebuild().unwrap(),
        &key("plate"),
        HistoryMode::Strict,
    )
    .unwrap()
    .bytes
}

fn plate() -> feruscad_kernel::Solid {
    block(v3(20., 16., 10.), BoxPosition::Corner(ORIGIN)).unwrap()
}

fn fixed() -> Vec<u8> {
    let hole = cylinder(
        3.,
        14.,
        RoundOptions {
            at: v3(10., 8., -2.),
            ..Default::default()
        },
    )
    .unwrap();
    write_solidworks_fixed("Drilled", &plate().cut(&hole).unwrap(), Placement::STILL)
        .unwrap()
        .bytes
}

fn open(bytes: &[u8]) -> Session {
    Exchange::open(Inputs::new("source", bytes), Limits::default()).unwrap()
}

fn convert(session: &Session, selection: Selection, target: Target) -> Vec<u8> {
    let mut bytes = vec![];
    let plan = session
        .plan(session.select(selection).unwrap(), target, Policy::Standard)
        .unwrap();
    plan.execute(&mut bytes, |_| {})
        .unwrap_or_else(|e| panic!("{target:?}: {e}"));
    bytes
}

fn measure(
    session: &Session,
    selection: Selection,
) -> (f64, feruscad_kernel::V3, feruscad_kernel::V3) {
    let stl = convert(session, selection, Target::StlBinary);
    let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
    let bounds = mesh.bounds().unwrap();
    (mesh.volume(), bounds.low, bounds.high)
}

fn has(session: &Session, reason: &str) -> bool {
    session
        .inspect()
        .transfers
        .iter()
        .any(|t| t.reason == reason && t.origin == Origin::Imported)
}

#[test]
fn both_writers_reach_exact_and_mesh_targets() {
    for (bytes, hole) in [(editable(), false), (fixed(), true)] {
        let volume = if hole {
            3200. - 90. * std::f64::consts::PI
        } else {
            3200.
        };
        assert_eq!(
            solidworks_format("wrong.sldasm", &bytes),
            Some(Format::Sldprt)
        );
        let session = open(&bytes);
        let inv = session.inspect();
        assert_eq!(
            (inv.format, inv.millimeters_per_unit),
            (Format::Sldprt, Some(1000.))
        );
        assert!(inv.transfers.iter().any(
            |t| t.reason == "solidworks_read_only_history" && t.outcome == Outcome::Unsupported
        ));
        for reason in [
            "physical_scale_to_mm",
            "solidworks_metadata_omitted",
            "no_native_validation",
        ] {
            assert!(has(&session, reason));
        }
        assert_eq!(inv.solidworks_history.len(), 1);
        let history = &inv.solidworks_history[0];
        assert_eq!(history.configuration.as_deref(), Some("Default"));
        if !hole {
            assert!(history.features.iter().any(
                |f| f.kind == "Boss-Extrude" && f.dimensions.iter().any(|d| d.value == "10mm")
            ));
            assert!(history.equations.iter().any(|e| e == "\"height\" = 10mm"));
        }
        for target in [
            Target::Step,
            Target::Xt,
            Target::Xb,
            Target::Iges,
            Target::Fcstd,
            Target::Glb,
            Target::Threemf,
            Target::StlBinary,
            Target::Obj,
            #[cfg(feature = "inventor")]
            Target::Ipt,
        ] {
            let saved = convert(&session, Selection::Whole, target);
            let mut input = Inputs::new("saved", &saved);
            if matches!(target, Target::StlBinary | Target::Obj) {
                input.unit = Some(FileUnit::Millimeter);
            }
            let reopened = Exchange::open(input, Limits::default()).unwrap();
            let (v, low, high) = measure(&reopened, Selection::Whole);
            assert!((v - volume).abs() < 3., "{target:?}: {v}");
            assert!(
                low.distance_to(ORIGIN) < 1e-4 && high.distance_to(v3(20., 16., 10.)) < 1e-4,
                "{target:?}: {low:?} {high:?}"
            );
            if matches!(
                target,
                Target::Step | Target::Xt | Target::Xb | Target::Iges | Target::Fcstd | Target::Ipt
            ) {
                let xb = convert(&reopened, Selection::Whole, Target::Xb);
                let body = read_parasolid(&xb).unwrap().bodies.remove(0);
                assert_eq!(body.solid.face_numbers().iter().any(|&id|matches!(body.solid.surface(id),Some(Surface::Cylinder{radius,..}) if (radius-3.).abs()<1e-6)),hole,"{target:?}");
            }
        }
    }
}

#[test]
#[ignore = "requires SW_CC0 and SW_EVIDENCE for the offline geometry check"]
fn offline() {
    let dir = std::path::PathBuf::from(std::env::var("SW_EVIDENCE").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let cc0 = std::fs::read(std::env::var("SW_CC0").unwrap()).unwrap();
    for (name, bytes) in [("blind", cc0), ("editable", editable()), ("fixed", fixed())] {
        assert_eq!(solidworks_format("source", &bytes), Some(Format::Sldprt));
        let session = open(&bytes);
        assert_eq!(session.inspect().definitions.known, 1);
        if name == "blind" {
            assert!((measure(&session, Selection::Whole).0 - 31500.).abs() < 1e-3);
            assert!(
                session.inspect().solidworks_history[0]
                    .features
                    .iter()
                    .any(|f| f.name == "Cut-Extrude1")
            );
        } else {
            std::fs::write(dir.join(format!("{name}.SLDPRT")), bytes).unwrap();
        }
        for (ext, target) in [("step", Target::Step), ("FCStd", Target::Fcstd)] {
            std::fs::write(
                dir.join(format!("{name}.{ext}")),
                convert(&session, Selection::Whole, target),
            )
            .unwrap();
        }
    }
}

#[test]
fn multibody_raw_and_compressed_partitions_keep_local_placements_and_color() {
    let red = plate().painted().with_color("#ff0000".parse().unwrap());
    let plain = plate().painted();
    let group = ParasolidAssembly::Group {
        name: ParasolidName::new("plates").unwrap(),
        children: vec![
            (
                Placement::STILL,
                ParasolidAssembly::part("red", &red).unwrap(),
            ),
            (
                Placement::shift(v3(24., 0., 0.)).unwrap(),
                ParasolidAssembly::part("plain", &plain).unwrap(),
            ),
        ],
    };
    let xb = write_parasolid_xb(&group, ParasolidSchema::V13006)
        .unwrap()
        .data;
    for (path, data) in [(PARTITION, xb.clone()), ("Contents/Config-0", zlib(&xb))] {
        let session = open(&compound(&[(path, &data)]));
        assert!(has(&session, "solidworks_inventory_unavailable"));
        assert_eq!(session.inspect().definitions.known, 2);
        let (v, low, high) = measure(&session, Selection::Whole);
        assert!((v - 6400.).abs() < 1e-5 && low == ORIGIN && high == v3(44., 16., 10.));
        let out = read_parasolid(&convert(&session, Selection::Whole, Target::Xt)).unwrap();
        assert_eq!(
            out.bodies
                .iter()
                .find(|b| b.name.as_deref() == Some("red"))
                .unwrap()
                .painted()
                .unwrap()
                .triangle_colors()[feruscad_kernel::Id::new(0)],
            Some("#ff0000".parse().unwrap())
        );
    }
}

#[test]
fn a_partial_index_keeps_the_active_saved_solid() {
    let part = editable();
    let index = stream(&part, "swXmlContents/Features");
    let index = String::from_utf8(index)
        .unwrap()
        .replace("swID=\"0\"", "swID=\"2\"")
        .replace(
            "</swSolidWorks>",
            r#"<swFeature swName="Pad &amp; boss" swType="Boss-Extrude"/></swSolidWorks>"#,
        );
    let partition = stream(&part, PARTITION);
    let bytes = compound(&[
        ("Contents/Config-2-Partition", &partition),
        (PARTITION, b"other configuration"),
        ("swXmlContents/Features", index.as_bytes()),
        ("swXmlContents/KeyWords", b"<Keywords><broken>"),
    ]);
    let session = open(&bytes);
    assert!(has(&session, "solidworks_inventory_incomplete"));
    assert_eq!(
        session.inspect().solidworks_history[0].features[0].name,
        "Pad & boss"
    );
    assert_eq!(
        session.inspect().solidworks_history[0]
            .configuration
            .as_deref(),
        Some("Default")
    );
    assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-6);
    let ambiguous = compound(&[
        ("Contents/Config-2-Partition", &partition),
        (PARTITION, &partition),
    ]);
    assert!(Exchange::open(Inputs::new("p", &ambiguous), Limits::default()).is_err());
}

fn tree(links: &[(&str, &str, bool)]) -> String {
    let mut files = String::new();
    let mut models = String::new();
    let mut instances = String::new();
    for (i, (name, transform, suppressed)) in links.iter().enumerate() {
        let ty = if name.to_ascii_lowercase().ends_with(".sldasm") {
            "ASSEMBLY"
        } else {
            "PART"
        };
        let flag = if *suppressed { "YES" } else { "NO" };
        files += &format!(r#"<swFile id="f{i}" swDocType="{ty}" swPath="{name}"/>"#);
        models +=
            &format!(r#"<swModel id="m{i}" swFileRef="f{i}" swConfigurationName="Default"/>"#);
        instances += &format!(
            r#"<swReference id="{i}" swModelRef="m{i}" swSuppressed="{flag}" swTransform="{transform}"/>"#
        );
    }
    format!(
        r#"<swSolidWorks><swHeader><swFile id="root" swDocType="ASSEMBLY" swPath="root.sldasm"/>{files}</swHeader>
        <swModelList><swModel id="base" swFileRef="root">{instances}</swModel>{models}</swModelList>
        <swConfigurationList><swConfiguration swName="Default" swModelRef="base" swMostRecentConfiguration="YES"/></swConfigurationList></swSolidWorks>"#
    )
}

fn assembly(links: &[(&str, &str, bool)]) -> Vec<u8> {
    compound(&[(TREE, tree(links).as_bytes())])
}

fn resolve(root: &[u8], deps: &[(&str, &[u8])]) -> Result<Session, ExchangeError> {
    let mut input = Inputs::new("Root.SLDASM", root);
    input.dependencies = deps
        .iter()
        .map(|&(name, bytes)| Input { name, bytes })
        .collect();
    Exchange::open(input, Limits::default())
}

#[test]
fn invalid_supplied_files_keep_the_member_name_and_assembly_report() {
    for (name, data, cause) in [
        (
            "sub.sldasm",
            &b"version https://git-lfs.github.com/spec/v1\n"[..],
            "invalid supplied member",
        ),
        (
            "plate.sldprt",
            &b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"[..],
            "short compound sector",
        ),
    ] {
        let root = assembly(&[(name, STILL, false)]);
        let error = resolve(&root, &[(name, data)]).unwrap_err();
        let ExchangeError::InvalidSource {
            reason: Refusal::InvalidInput { message },
            inventory,
        } = error
        else {
            panic!("{error}");
        };
        assert!(
            message.contains(name) && message.contains(cause),
            "{message}"
        );
        assert_eq!(inventory.name, "Root.SLDASM");
        assert_eq!(inventory.format, Format::Sldasm);
        assert!(
            inventory
                .transfers
                .iter()
                .any(|t| t.reason == "solidworks_incomplete")
        );
    }
}

#[test]
fn opening_an_oversized_member_directory_keeps_the_limit_refusal() {
    let root = assembly(&[("sub.sldasm", STILL, false)]);
    let sub = v4_archive(&vec![(TREE, &[][..]); 16385]);
    assert!(matches!(
        resolve(&root, &[("sub.sldasm", &sub)]),
        Err(ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        })
    ));
}

#[test]
fn member_discovery_charges_stored_and_inflated_bytes_across_assemblies() {
    let root = tree(&[("sub.sldasm", STILL, false)]);
    let xml = tree(&[("plate.sldprt", STILL, false)]);
    let packed = zlib(xml.as_bytes());
    let sub = compound(&[(&format!("{TREE}__ZLB"), &packed)]);
    let cost = packed.len() + xml.len();
    let mut left = root.len() + 2 * cost - 1;
    assert_eq!(
        solidworks_members_within(&compound(&[(TREE, root.as_bytes())]), &mut left).unwrap(),
        ["sub.sldasm"]
    );
    assert_eq!(left, 2 * cost - 1);
    assert_eq!(
        solidworks_members_within(&sub, &mut left).unwrap(),
        ["plate.sldprt"]
    );
    assert_eq!(left, cost - 1);
    assert_eq!(
        solidworks_members_within(&sub, &mut left),
        Err(Refusal::LimitExceeded)
    );
    assert_eq!(left, 0);

    let mut left = cost;
    assert_eq!(
        solidworks_members_within(&sub, &mut left).unwrap(),
        ["plate.sldprt"]
    );
    assert_eq!(left, 0);

    let mut trailing = packed;
    trailing.push(0);
    let broken = compound(&[(&format!("{TREE}__ZLB"), &trailing)]);
    let mut left = cost + 10;
    assert!(matches!(
        solidworks_members_within(&broken, &mut left),
        Err(Refusal::InvalidInput { .. })
    ));
    assert_eq!(left, 9);
}

#[test]
fn nested_shared_placements_compose_in_world_mm_and_omit_suppressed() {
    let part = editable();
    let sub = assembly(&[(
        r"C:\work\Plate.SLDPRT",
        "1 0 0 0 0 1 0 0 0 0 1 0 0.01 0 0 1",
        false,
    )]);
    let root = assembly(&[
        (
            "dir/sub.sldasm",
            "0.6 0.8 0 0 -0.8 0.6 0 0 0 0 1 0 0.05 0.02 0.03 1",
            false,
        ),
        ("sub.sldasm", STILL, false),
        ("omitted.sldprt", "", true),
    ]);
    assert_eq!(
        solidworks_format("wrong.sldprt", &root),
        Some(Format::Sldasm)
    );
    assert_eq!(solidworks_members(&root).unwrap(), ["sub.sldasm"]);
    assert_eq!(solidworks_members(&sub).unwrap(), ["plate.sldprt"]);
    let session = resolve(
        &root,
        &[("supplied/PLATE.sldprt", &part), ("Sub.SLDASM", &sub)],
    )
    .unwrap();
    let inv = session.inspect();
    assert_eq!((inv.definitions.known, inv.occurrences.known), (1, 2));
    assert!(has(&session, "solidworks_suppressed_occurrence"));
    let ids = &inv.items[0].occurrences;
    assert_ne!(ids[0], ids[1]);
    for (id, want_low, want_high) in [
        (&ids[0], v3(43.2, 28., 30.), v3(68., 53.6, 40.)),
        (&ids[1], v3(10., 0., 0.), v3(30., 16., 10.)),
    ] {
        let selected = Selection::Subset(vec![id.clone()]);
        let (volume, low, high) = measure(&session, selected);
        assert!(
            (volume - 3200.).abs() < 0.01
                && low.distance_to(want_low) < 1e-4
                && high.distance_to(want_high) < 1e-4,
            "{volume} {low:?} {high:?}"
        );
    }
    let out = read_parasolid(&convert(&session, Selection::Whole, Target::Xb)).unwrap();
    assert_eq!((out.bodies.len(), out.occurrences.len()), (1, 2));
}

#[test]
fn missing_nested_members_are_reported_once_and_ambiguous_or_cyclic_links_fail() {
    let root = assembly(&[("sub.sldasm", STILL, false), ("x.sldprt", STILL, false)]);
    let sub = assembly(&[("X.SLDPRT", STILL, false), ("y.sldprt", STILL, false)]);
    let error = resolve(&root, &[("sub.sldasm", &sub)]).unwrap_err();
    assert!(
        matches!(
            &error,
            ExchangeError::InvalidSource {
                reason: Refusal::MissingMembers { members, skipped },
                ..
            } if members == &["x.sldprt", "y.sldprt"] && skipped.is_empty()
        ),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "missing supplied members x.sldprt, y.sldprt"
    );
    let error = resolve(&root, &[("sub.sldasm", &sub), ("other/Sub.SLDASM", &sub)]).unwrap_err();
    assert!(error.to_string().contains("ambiguous"));
    let cyclic = assembly(&[("root.sldasm", STILL, false)]);
    assert!(
        resolve(&root, &[("sub.sldasm", &cyclic)])
            .unwrap_err()
            .to_string()
            .contains("cyclic")
    );
}

#[test]
fn no_unplaced_or_embedded_geometry_can_disappear() {
    for transform in [
        "-1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1",
        "1 0 0 0 0.1 1 0 0 0 0 1 0 0 0 0 1",
        "1 0 0 0 0 2 0 0 0 0 1 0 0 0 0 1",
        "1 0 0 0 0 1 0 0 0 0 1 0 NaN 0 0 1",
    ] {
        let input = assembly(&[("plate.sldprt", transform, false)]);
        assert!(
            solidworks_members(&input)
                .unwrap_err()
                .to_string()
                .contains("non-rigid")
        );
    }
    let inactive = assembly(&[("absent.sldprt", "", true)]);
    assert!(
        resolve(&inactive, &[])
            .unwrap_err()
            .to_string()
            .contains("no active occurrences")
    );
    let part = editable();
    let tree = tree(&[("plate.sldprt", STILL, false)]);
    for invalid in [
        tree.replace("swSuppressed=\"NO\"", "swSuppressed=\"MAYBE\""),
        tree.replace(
            "swSuppressed=",
            "swIsVirtualComponent=\"YES\" swSuppressed=",
        ),
        tree.replace("plate.sldprt", "bad:plate.sldprt"),
        tree.replace(
            "swConfigurationName=\"Default\"",
            "swConfigurationName=\"Other\"",
        ),
        tree.replace("swTransform=", "swTransform=\"\" swTransform="),
    ] {
        assert!(solidworks_members(&compound(&[(TREE, invalid.as_bytes())])).is_err());
    }
    for feature in [
        ("Contents/Config-0-ResolvedFeatures", b"moWeld_c".as_slice()),
        (
            "swXmlContents/KeyWords",
            br#"<Keywords><Feature Name="Cut1" Type="Cut-Extrude"/></Keywords>"#,
        ),
    ] {
        let cut = compound(&[(TREE, tree.as_bytes()), feature]);
        assert!(
            resolve(&cut, &[("plate.sldprt", &part)])
                .unwrap_err()
                .to_string()
                .contains("assembly-level")
        );
    }
    let cut = compound(&[
        (TREE, tree.as_bytes()),
        (PARTITION, &stream(&part, PARTITION)),
    ]);
    assert!(
        resolve(&cut, &[("plate.sldprt", &part)])
            .unwrap_err()
            .to_string()
            .contains("assembly-level")
    );
}

fn limited(bytes: &[u8], expanded_bytes: usize) -> Result<Session, ExchangeError> {
    Exchange::open(
        Inputs::new("source", bytes),
        Limits {
            expanded_bytes,
            ..Default::default()
        },
    )
}

#[test]
fn shared_sector_chains_and_zlib_expansion_each_consume_the_input_allowance() {
    let partition = stream(&editable(), PARTITION);
    let mut bytes = compound(&[
        (PARTITION, &partition),
        ("swXmlContents/Features", &vec![b' '; 65536]),
        ("swXmlContents/KeyWords", b""),
    ]);
    let entry = |name: &str| {
        let name = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        bytes
            .as_chunks::<128>()
            .0
            .iter()
            .position(|row| row[66] == 2 && row.starts_with(&name))
            .unwrap()
            * 128
            + 116
    };
    let start = entry("Features");
    let dest = entry("KeyWords");
    bytes.copy_within(start..start + 12, dest);
    assert!(bytes.len() < 100000);
    assert_eq!(
        limited(&bytes, 200000).unwrap().inspect().definitions.known,
        1
    );
    let bomb = compound(&[(PARTITION, &zlib(&vec![0; 200000]))]);
    for input in [&bytes, &bomb] {
        assert!(matches!(
            limited(input, 100000),
            Err(ExchangeError::InvalidSource {
                reason: Refusal::LimitExceeded,
                ..
            })
        ));
    }
}

#[test]
fn truncation_corruption_cancellation_and_triangle_limits_are_enforced() {
    let part = editable();
    let mut data = zlib(&stream(&part, PARTITION));
    let mut damaged = part.clone();
    damaged[30] = 0;
    for bytes in [
        &part[..part.len() - 1],
        &damaged,
        &compound(&[(PARTITION, &data[..data.len() - 1])]),
    ] {
        assert!(Exchange::open(Inputs::new("test.sldprt", bytes), Limits::default()).is_err());
    }
    *data.last_mut().unwrap() ^= 1;
    assert!(
        Exchange::open(
            Inputs::new("source", &compound(&[(PARTITION, &data)])),
            Limits::default()
        )
        .is_err()
    );
    let budget = Budget {
        stop: Some(Arc::new(AtomicBool::new(true))),
        ..Default::default()
    };
    assert!(matches!(
        Exchange::open(
            Inputs::new("p", &part),
            Limits {
                budget,
                ..Default::default()
            }
        ),
        Err(ExchangeError::Budget(Limit::Stopped))
    ));
    for limits in [
        Limits {
            triangles: 11,
            ..Default::default()
        },
        Limits {
            encoded_triangles: 11,
            ..Default::default()
        },
    ] {
        let session = Exchange::open(Inputs::new("p", &part), limits).unwrap();
        let selection = session.select(Selection::Whole).unwrap();
        assert!(matches!(
            session.plan(selection, Target::StlBinary, Policy::Standard),
            Err(Refusal::LimitExceeded)
        ));
    }
}

#[test]
fn non_solid_beside_a_ball_is_reported_but_a_broken_solid_stops_the_import() {
    let header = "T51 : TRANSMIT FILE created by modeller version 130000017 SCH_1300000_130060 ";
    let ball = concat!(
        "12 2 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 1 1 5 8 0 0 3 0 0 ",
        "19 3 1 0 2 4 0 6 V19 4 2 0 2 0 3 5 S",
        "13 5 3 0 2 0 7 0 0 4 0 13 6 4 0 0 0 0 0 0 3 7 ",
        "14 7 5 0 ?0 0 0 5 8 +0 0 0 0 6 53 8 6 0 7 0 0 0 +0 0 0 .005 0 0 1 1 0 0 ",
    );
    let source = |kind, with_ball| {
        let roots = if with_ball {
            format!("74 2 1 2 0 2 12 {ball}")
        } else {
            "74 1 1 1 0 12 ".into()
        };
        let text = format!(
            "{header}{roots}12 12 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 {kind} 1 0 0 0 0 0 0 0 1 0 "
        );
        compound(&[(PARTITION, text.as_bytes())])
    };
    let session = open(&source(6, true));
    assert_eq!(session.inspect().definitions.known, 1);
    assert!(has(&session, "solidworks_non_solid_body"));
    assert!((measure(&session, Selection::Whole).0 - 500. * std::f64::consts::PI / 3.).abs() < 5.);
    for (data, why) in [
        (source(6, false), "no closed solid"),
        (source(1, true), "unsupported body"),
    ] {
        assert!(
            Exchange::open(Inputs::new("part", &data), Limits::default())
                .unwrap_err()
                .to_string()
                .contains(why)
        );
    }
}

fn declaration(name: &str) -> Vec<u8> {
    let mut record = vec![255, 255, 2, 0];
    record.extend((name.len() as u16).to_le_bytes());
    record.extend(name.as_bytes());
    record
}

#[test]
fn assembly_feature_declarations_and_localized_keywords_cannot_hide_cuts() {
    let part = editable();
    let xml = tree(&[("plate.sldprt", STILL, false)]);
    let read = |path: &str, data: &[u8]| {
        resolve(
            &compound(&[(TREE, xml.as_bytes()), (path, data)]),
            &[("plate.sldprt", &part)],
        )
    };
    let path = "Contents/Config-0-ResolvedFeatures";
    let mut harmless = declaration("moFilletSurfIdRep_c");
    harmless.extend(declaration("moWzdHoleSurfIdRep_c"));
    harmless.extend(b"label moRevCut_c");
    assert!((measure(&read(path, &harmless).unwrap(), Selection::Whole).0 - 3200.).abs() < 1e-5);
    for name in [
        "moICE_c",
        "moRevCut_c",
        "moRevCutThin_c",
        "moRevolution_c",
        "moSweep_c",
        "moSurfCut_c",
        "moCombineBodies_c",
        "moMirrorSolid_c",
        "moShell_c",
        "Fillet_c",
        "VarFillet_c",
        "Chamfer_c",
        "moExtrusion_c",
        "moCut_c",
        "moHoleWzd_c",
        "moWeld_c",
        "NewFeature_c",
    ] {
        let mut records = harmless.clone();
        records.extend(declaration(name));
        let error = read(path, &records).unwrap_err().to_string();
        assert!(
            error.contains("assembly-level") && error.contains(name),
            "{name}: {error}"
        );
    }
    for kind in [
        "Extrusion",
        "Revolution",
        "Revolve",
        "Sweep",
        "Fillet",
        "Chamfer",
        "Cut",
        "Hole",
        "Weld",
        "Mirror",
        "Shell",
        "Combine",
    ] {
        for (tag, ty) in [(kind, "Linear austragen"), ("Feature", kind)] {
            let index = format!(r#"<Keywords><{tag} Name="Schnitt" Type="{ty}"/></Keywords>"#);
            assert!(
                read("swXmlContents/KeyWords", index.as_bytes())
                    .unwrap_err()
                    .to_string()
                    .contains("assembly-level"),
                "{index}"
            );
        }
    }
}

#[test]
fn nested_components_must_match_their_supplied_assembly() {
    let plate = editable();
    let sub = assembly(&[("plate.sldprt", STILL, false)]);
    let deps = [
        ("plate.sldprt", plate.as_slice()),
        ("sub.sldasm", sub.as_slice()),
    ];
    let child = r#"<swFile id="child" swDocType="PART" swPath="PLATE.sldprt"/>"#;
    let model = format!(
        r#"swConfigurationName="Default">
        <swReference id="14" swModelRef="pin" swFlexible="NO" swSuppressed="NO" swTransform="{STILL}"/>
        </swModel><swModel id="pin" swFileRef="child"/>"#
    );
    let xml = tree(&[("sub.sldasm", STILL, false)])
        .replace("</swHeader>", &format!("{child}</swHeader>"))
        .replace(r#"swConfigurationName="Default"/>"#, &model);
    let read = |doc: &str| resolve(&compound(&[(TREE, doc.as_bytes())]), &deps);
    let session = read(&xml).unwrap();
    assert_eq!(session.inspect().occurrences.known, 1);
    for doc in [
        xml.replace("swFlexible=\"NO\"", "swFlexible=\"YES\""),
        xml.replace("swModelRef=\"m0\"", "swModelRef=\"m0\" swFlexible=\"YES\""),
    ] {
        assert!(
            read(&doc)
                .unwrap_err()
                .to_string()
                .contains("flexible component")
        );
    }
    for doc in [
        xml.replace("PLATE.sldprt", "other.sldprt"),
        xml.replace(
            r#"swFlexible="NO" swSuppressed="NO""#,
            r#"swSuppressed="YES""#,
        ),
        xml.replace(
            &format!(r#"swFlexible="NO" swSuppressed="NO" swTransform="{STILL}""#),
            r#"swTransform="1 0 0 0 0 1 0 0 0 0 1 0 0.5 0 0 1""#,
        ),
    ] {
        assert!(
            read(&doc)
                .unwrap_err()
                .to_string()
                .contains("nested references disagree"),
            "{doc}"
        );
    }
}

#[test]
fn a_section_length_that_is_also_a_zlib_header_is_still_framed() {
    let xb = write_parasolid_xb(
        &ParasolidAssembly::part("p", &plate().painted()).unwrap(),
        ParasolidSchema::V13006,
    )
    .unwrap()
    .data;
    let marker = &stream(&editable(), PARTITION)[4..20];
    let mut framed = 2392u32.to_le_bytes().to_vec();
    framed.extend(marker);
    for piece in xb.chunks(338) {
        let compressed = zlib(piece);
        framed.extend((piece.len() as u32).to_le_bytes());
        framed.extend((compressed.len() as u32).to_le_bytes());
        framed.extend(compressed);
    }
    framed.extend([0; 8]);
    assert_eq!(framed.len(), 2396);
    assert_eq!(&framed[..2], &[0x58, 0x09]);
    for bytes in [&framed, &zlib(&framed)] {
        let part = open(&compound(&[(PARTITION, bytes)]));
        assert!((measure(&part, Selection::Whole).0 - 3200.).abs() < 1e-5);
    }
}

#[test]
fn oversized_indexes_and_unnamed_features_leave_the_active_solid_intact() {
    let partition = stream(&editable(), PARTITION);
    let features = br#"<swSolidWorks>
        <swConfigurationList>
            <swConfiguration swName="Default" swID="1" swMostRecentConfiguration="YES"/>
        </swConfigurationList>
        <swExtFeatureList>
            <swExtFeature swName="" swType="x"/>
            <swExtFeature swName="Sketch1" swType="Profile"/>
        </swExtFeatureList>
    </swSolidWorks>"#;
    for index in [
        "<Keywords/>".to_owned(),
        format!(
            "<Keywords>{}</Keywords>",
            "<Feature Name=\"n\"/>".repeat(65536)
        ),
        format!(
            "<Keywords>{}{}</Keywords>",
            "<Group>".repeat(64),
            "</Group>".repeat(64)
        ),
    ] {
        let part = compound(&[
            (PARTITION, b"other"),
            ("Contents/Config-1-Partition", &partition),
            ("swXmlContents/Features", features),
            ("swXmlContents/KeyWords", index.as_bytes()),
        ]);
        let session = limited(&part, 64 << 20).unwrap();
        let history = &session.inspect().solidworks_history[0];
        assert_eq!(history.configuration.as_deref(), Some("Default"));
        assert_eq!(history.features[0].name, "Sketch1");
        assert!(has(&session, "solidworks_inventory_incomplete"));
        assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    }
}

#[test]
fn hidden_occurrences_and_distinct_source_paths_are_reported() {
    let part = editable();
    let xml = tree(&[
        ("a/plate.sldprt", STILL, false),
        ("b/PLATE.SLDPRT", STILL, false),
    ])
    .replacen("swSuppressed=", r#"swHidden="YES" swSuppressed="#, 1);
    let read = |s: &str| {
        resolve(
            &compound(&[(TREE, s.as_bytes())]),
            &[("plate.sldprt", &part)],
        )
        .unwrap()
    };
    let session = read(&xml);
    assert_eq!(session.inspect().occurrences.known, 2);
    assert!(has(&session, "solidworks_hidden_occurrence"));
    assert!(has(&session, "solidworks_distinct_paths"));
    let same = read(&xml.replace("b/PLATE", r"A\PLATE"));
    assert_eq!(same.inspect().occurrences.known, 2);
    assert!(!has(&same, "solidworks_distinct_paths"));
}

#[test]
fn only_empty_or_verified_non_solid_ghost_partitions_are_safe_to_omit() {
    let plate = editable();
    let xml = tree(&[("plate.sldprt", STILL, false)]);
    let read = |ghost: &[u8]| {
        resolve(
            &compound(&[
                (TREE, xml.as_bytes()),
                ("Contents/Config-0-GhostPartition", ghost),
            ]),
            &[("plate.sldprt", &plate)],
        )
    };
    assert_eq!(read(&[]).unwrap().inspect().occurrences.known, 1);
    let wire=b"T51 : TRANSMIT FILE created by modeller version 130000017 SCH_1300000_130060 74 1 1 1 0 12 12 12 7 0 0 0 0 0 0 1e3 1e-8 0 0 0 1 0 6 1 0 0 0 0 0 0 0 1 0 ";
    let session = read(wire).unwrap();
    assert!(has(&session, "solidworks_non_solid_body"));
    assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    assert!(
        read(&stream(&plate, PARTITION))
            .unwrap_err()
            .to_string()
            .contains("assembly-level solid")
    );
    assert!(
        read(b"unknown")
            .unwrap_err()
            .to_string()
            .contains("unreadable assembly ghost")
    );
}

#[test]
fn optional_equation_and_feature_limits_preserve_a_single_saved_partition() {
    let part = editable();
    let partition = stream(&part, PARTITION);
    let keywords = stream(&part, "swXmlContents/KeyWords");
    let features = stream(&part, "swXmlContents/Features");
    let deep = format!(
        "<swSolidWorks>{}{}</swSolidWorks>",
        "<Group>".repeat(64),
        "</Group>".repeat(64)
    );
    let mut assignment = vec![255, 254, 255, 5];
    assignment.extend("\"x\"=1".encode_utf16().flat_map(u16::to_le_bytes));
    let equations = assignment.repeat(16385);
    for (index, archive) in [
        (features.as_slice(), equations.as_slice()),
        (deep.as_bytes(), &[][..]),
    ] {
        let bytes = compound(&[
            (PARTITION, &partition),
            ("Contents/Config-0", archive),
            ("swXmlContents/Features", index),
            ("swXmlContents/KeyWords", &keywords),
        ]);
        let session = open(&bytes);
        assert!(has(&session, "solidworks_inventory_incomplete"));
        assert!(session.inspect().solidworks_history[0].equations.is_empty());
        assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    }
}

const CONFIG: &str = "Contents/Config-0";
const RESOLVED: &str = "Contents/Config-0-ResolvedFeatures";
const FEATURES: &str = "swXmlContents/Features";
const KEYWORDS: &str = "swXmlContents/KeyWords";

fn wrapped(data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![
        0x23, 0x1d, 0xd5, 0x71, 0xda, 0x81, 0x48, 0xa2, 0xa8, 0x58, 0x98, 0xb2, 0x1b, 0x89, 0xef,
        0x99,
    ];
    let compressed = zlib(data);
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend((compressed.len() as u32).to_le_bytes());
    bytes.extend(compressed);
    bytes.extend([0; 8]);
    bytes
}

#[test]
fn document_records_and_component_patterns_can_coexist_with_mates() {
    let plate = editable();
    let tree = tree(&[("plate.sldprt", STILL, false)]);
    let read = |config: &[u8], features: &[u8]| {
        let source = compound(&[
            (TREE, tree.as_bytes()),
            (CONFIG, config),
            (RESOLVED, features),
        ]);
        resolve(&source, &[("plate.sldprt", &plate)])
    };
    // keep the full units, equation and light records from the writer
    let settings = stream(&plate, CONFIG);
    assert_eq!(&settings[6..14], b"moPart_c");
    let mut config = declaration("moAssembly_c");
    config.extend(&settings[14..]);
    for name in [
        "moNodeName_c",
        "moVisualProperties_c",
        "moUnitsTable_c",
        "moUnitComponent_c",
        "gcCurvatureObject_c",
        "moTransRefPlaneData_c",
        "moReference_c",
        "moRelMgr_c",
        "moEnvFolder_c",
        "moView_c",
        "moDirectionLight_c",
        "moAmbientLight_c",
        "moAnnotationView_c",
        "moMateGroup_c",
        "moMateConcentric",
    ] {
        config.extend(declaration(name));
    }
    let mut features = Vec::new();
    for name in [
        "moReference_c",
        "moLocalLPattern_c",
        "moLocalCirPattern_c",
        "moReferencePattern_c",
        "moExtFeature_c",
        "moMateWidth",
        "moMateSymmetric",
        "moMateLimitDistanceDim_c",
        "moDisplayAngularDim_c",
        "AngleDim_c",
        "moAngleParameter_c",
        "moConfigTableFolder_c",
        "moNativeConfigurationTableFeature_c",
    ] {
        features.extend(declaration(name));
    }
    let session = read(&config, &features).unwrap();
    assert!(!has(&session, "solidworks_assembly_features_unchecked"));
    assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    for change in [
        declaration("moICE_c"),
        declaration("Fillet_c"),
        b"PS\0\0".to_vec(),
    ] {
        let mut modified = config.clone();
        modified.extend(change);
        assert!(
            read(&modified, &features)
                .unwrap_err()
                .to_string()
                .contains("assembly-level")
        );
    }
    assert!(read(&settings, &features).is_err());
    assert!(read(&config, &declaration("UnknownFeature_c")).is_err());
    let mut damaged = features.clone();
    damaged.extend(declaration("moICE_c"));
    damaged.pop();
    assert!(
        read(&config, &damaged)
            .unwrap_err()
            .to_string()
            .contains("truncated assembly-level class")
    );
}

#[test]
fn wrapped_streams_use_one_directory_and_one_byte_allowance() {
    let plate = editable();
    let xml = tree(&[("plate.sldprt", STILL, false)]);
    let tree_data = wrapped(xml.as_bytes());
    let part_data = wrapped(&stream(&plate, PARTITION));
    let part = compound(&[(&format!("{PARTITION}__ZLB"), &part_data)]);
    let root = compound(&[
        (&format!("{TREE}__zlb"), &tree_data),
        (CONFIG, &declaration("moAssembly_c")),
        (
            &format!("{RESOLVED}__ZLB"),
            &wrapped(&declaration("moReference_c")),
        ),
    ]);
    assert_eq!(solidworks_format("unknown", &root), Some(Format::Sldasm));
    assert_eq!(solidworks_members(&root).unwrap(), ["plate.sldprt"]);
    assert_eq!(solidworks_format("unknown", &part), Some(Format::Sldprt));
    let session = resolve(&root, &[("plate.sldprt", &part)]).unwrap();
    assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    let collision = compound(&[
        (TREE, xml.as_bytes()),
        (&format!("{TREE}__ZLB"), &tree_data),
    ]);
    assert!(solidworks_members(&collision).is_err());
    let mut broken = tree_data;
    broken[16] ^= 1;
    assert!(solidworks_members(&compound(&[(&format!("{TREE}__ZLB"), &broken)])).is_err());
    let large = compound(&[(&format!("{PARTITION}__ZLB"), &wrapped(&vec![0; 200000]))]);
    assert!(matches!(
        limited(&large, 100000),
        Err(ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        })
    ));
}

#[test]
fn every_present_assembly_index_must_be_readable_and_clear() {
    let plate = editable();
    let xml = tree(&[("plate.sldprt", STILL, false)]);
    let read = |extra: &[(&str, &[u8])]| {
        let mut streams = vec![(TREE, xml.as_bytes())];
        streams.extend_from_slice(extra);
        resolve(&compound(&streams), &[("plate.sldprt", &plate)])
    };
    let bare = read(&[]).unwrap();
    assert!(
        bare.inspect()
            .transfers
            .iter()
            .any(|t| t.reason == "solidworks_assembly_features_unchecked"
                && t.outcome == Outcome::Missing)
    );
    let clear = br#"<!--header--><Keywords><!--<Cut/>--><Sketch Name="s"/></Keywords><!--end-->"#;
    let checked = read(&[(KEYWORDS, clear)]).unwrap();
    assert!(!has(&checked, "solidworks_assembly_features_unchecked"));
    assert_eq!(checked.inspect().occurrences.known, 1);
    let cut =
        br#"<Keywords><!--saved--><Extrusion Name="Schnitt" Type="Linear austragen"/></Keywords>"#;
    let big = format!("<Keywords><Cut/>{}</Keywords>", "<Group/>".repeat(65535));
    for (path, data) in [
        (KEYWORDS, cut.as_slice()),
        (KEYWORDS, big.as_bytes()),
        (KEYWORDS, b"<Keywords><!--unfinished</Keywords>"),
        (FEATURES, b"<swSolidWorks>"),
        (CONFIG, b""),
        (CONFIG, b"garbage"),
        (RESOLVED, b""),
        (RESOLVED, b"garbage"),
        ("swXmlContents/KeyWords__ZLB", &zlib(cut)),
        (
            "swXmlContents/Features__ZLB",
            &wrapped(b"<swSolidWorks><Cut/></swSolidWorks>"),
        ),
        (
            "Contents/Config-0-ResolvedFeatures__ZLB",
            &wrapped(&declaration("moICE_c")),
        ),
        ("Contents/Config-0-ResolvedFeatures__ZLB", b"unknown"),
    ] {
        assert!(read(&[(path, data)]).is_err(), "{path}");
    }
    assert!(read(&[(KEYWORDS, clear), (RESOLVED, b"broken")]).is_err());
}

#[test]
fn a_component_needs_evidence_for_the_requested_default_configuration() {
    let plate = editable();
    let saved = stream(&plate, PARTITION);
    let root = assembly(&[("plate.sldprt", STILL, false)]);
    let read = |streams: &[(&str, &[u8])]| resolve(&root, &[("plate.sldprt", &compound(streams))]);
    let other = "Contents/Config-1-Partition";
    let index = |name: &str| {
        format!(
            r#"<swSolidWorks><swConfiguration swMostRecentConfiguration="YES" swName="{name}" swID="1"/></swSolidWorks>"#
        )
    };
    let wrapped_name = "swXmlContents/Features__ZLB";
    assert!(read(&[(other, &saved)]).is_err());
    assert!(read(&[(other, &saved), (PARTITION, &saved)]).is_err());
    for (path, data) in [
        (FEATURES, b"<swSolidWorks>".as_slice()),
        (wrapped_name, b"bad"),
        (wrapped_name, &wrapped(index("Long").as_bytes())),
        (FEATURES, index("Long").as_bytes()),
    ] {
        assert!(read(&[(other, &saved), (path, data)]).is_err());
        assert!(read(&[(PARTITION, &saved), (path, data)]).is_err());
    }
    for part in [
        read(&[(PARTITION, &saved)]),
        read(&[
            (other, &saved),
            (wrapped_name, &wrapped(index("Default").as_bytes())),
        ]),
    ] {
        assert!((measure(&part.unwrap(), Selection::Whole).0 - 3200.).abs() < 1e-5);
    }
    let alone = compound(&[(other, &saved), (FEATURES, b"damaged")]);
    assert!(has(&open(&alone), "solidworks_inventory_incomplete"));
}

#[test]
fn creation_times_must_agree_for_all_references_to_a_basename() {
    let part = editable();
    let xml = tree(&[
        ("a/plate.sldprt", STILL, false),
        ("b/PLATE.sldprt", STILL, false),
        ("plate.sldprt", STILL, false),
    ])
    .replace(r#"id="f1""#, r#"id="f1" swCreationTime="1111""#)
    .replace(r#"id="f2""#, r#"id="f2" swCreationTime="2222""#);
    let read = |xml: &str| {
        resolve(
            &compound(&[(TREE, xml.as_bytes())]),
            &[("plate.sldprt", &part)],
        )
    };
    assert!(
        read(&xml)
            .unwrap_err()
            .to_string()
            .contains("conflicting creation times")
    );
    // parent references that agree with each other but disagree with the supplied file also fail
    assert!(
        read(&xml.replace("2222", "1111"))
            .unwrap_err()
            .to_string()
            .contains("conflicting creation times")
    );
    let same = read(
        &xml.replace("1111", "1735689600")
            .replace("2222", "1735689600"),
    )
    .unwrap();
    assert_eq!(same.inspect().occurrences.known, 3);
    assert!(has(&same, "solidworks_distinct_paths"));
}

#[test]
fn nested_matching_uses_each_copy_once_and_tolerates_rounding() {
    let part = editable();
    let root = tree(&[("sub.sldasm", STILL, false)]).replace(
        "</swHeader>",
        r#"<swFile id="pin" swDocType="PART" swPath="plate.sldprt"/></swHeader>"#,
    );
    let nested = |a: &str, b: &str| {
        format!(
            r#"swConfigurationName="Default">
        <swReference id="11" swModelRef="p" swTransform="{a}"/>
        <swReference id="12" swModelRef="p" swTransform="{b}"/>
        </swModel><swModel id="p" swFileRef="pin"/>"#
        )
    };
    let read = |a: &str, b: &str, c: &str| {
        let xml = root.replace(r#"swConfigurationName="Default"/>"#, &nested(a, b));
        let sub = assembly(&[("plate.sldprt", STILL, false), ("plate.sldprt", c, false)]);
        resolve(
            &compound(&[(TREE, xml.as_bytes())]),
            &[("plate.sldprt", &part), ("sub.sldasm", &sub)],
        )
    };
    let shifted = "1 0 0 0 0 1 0 0 0 0 1 0 0.2 0 0 1";
    let noise = "1 6.1e-17 0 0 -6.1e-17 1 0 0 0 0 1 0 1e-18 0 0 1";
    assert_eq!(
        read(shifted, noise, shifted)
            .unwrap()
            .inspect()
            .occurrences
            .known,
        2
    );
    assert!(read(noise, STILL, shifted).is_err());
    assert!(read(shifted, "1 0 0 0 0 1 0 0 0 0 1 0 2e-9 0 0 1", shifted).is_err());
    // only the first of the two parent positions can match the second saved copy
    let middle = "1 0 0 0 0 1 0 0 0 0 1 0 8e-10 0 0 1";
    let far = "1 0 0 0 0 1 0 0 0 0 1 0 1.6e-9 0 0 1";
    assert_eq!(
        read(middle, STILL, far)
            .unwrap()
            .inspect()
            .occurrences
            .known,
        2
    );
}

#[test]
fn suppression_is_checked_after_the_entire_assembly_is_resolved() {
    let part = editable();
    let sub = assembly(&[("omit.sldprt", "", true)]);
    let deps = [
        ("sub.sldasm", sub.as_slice()),
        ("plate.sldprt", part.as_slice()),
    ];
    let root = assembly(&[("sub.sldasm", STILL, false), ("plate.sldprt", STILL, false)]);
    let session = resolve(&root, &deps).unwrap();
    assert!(has(&session, "solidworks_suppressed_occurrence"));
    assert_eq!(session.inspect().occurrences.known, 1);
    assert!((measure(&session, Selection::Whole).0 - 3200.).abs() < 1e-5);
    let empty = assembly(&[("sub.sldasm", STILL, false)]);
    assert!(
        resolve(&empty, &deps)
            .unwrap_err()
            .to_string()
            .contains("no active occurrences")
    );
}

fn nested_compound(storages: &[&str], streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    for s in storages {
        file.create_storage(s).unwrap();
    }
    for (name, bytes) in streams {
        file.create_stream(name).unwrap().write_all(bytes).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn v4_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut dir = Vec::new();
    for &(name, raw) in entries {
        let offset = body.len() as u32;
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw).unwrap();
        let packed = enc.finish().unwrap();
        let mut crc = flate2::Crc::new();
        crc.update(raw);
        let swapped: Vec<u8> = name.bytes().map(|b| b.rotate_left(4)).collect();
        let mut header = [0u8; 46];
        header[6..12].copy_from_slice(&[20, 0, 6, 0, 8, 0]);
        header[16..20].copy_from_slice(&crc.sum().to_le_bytes());
        header[20..24].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        header[28..32].copy_from_slice(&(swapped.len() as u32).to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        body.extend([0u8; 4]);
        body.extend(&header[6..32]);
        body.extend(&swapped);
        body.extend(&packed);
        dir.extend(&header);
        dir.extend(&swapped);
    }
    let start = body.len() as u32;
    let dir_size = dir.len() as u32;
    let count = entries.len() as u16;
    let mut out = vec![0, 0, 0, 0, 0, 0, 0, 4];
    out.extend(&body);
    out.extend(&dir);
    let mut eocd = [0u8; 22];
    eocd[8..10].copy_from_slice(&count.to_le_bytes());
    eocd[10..12].copy_from_slice(&count.to_le_bytes());
    eocd[12..16].copy_from_slice(&dir_size.to_le_bytes());
    eocd[16..20].copy_from_slice(&start.to_le_bytes());
    out.extend(&eocd);
    out
}

#[test]
fn feature_bodies_refused_in_cfb_and_v4_archive_for_parts_and_assemblies() {
    let part = editable();
    let partition = stream(&part, PARTITION);
    let index = stream(&part, FEATURES);
    let keys = stream(&part, KEYWORDS);
    let xb = write_parasolid_xb(
        &ParasolidAssembly::part("imported", &plate().painted()).unwrap(),
        ParasolidSchema::V13006,
    )
    .unwrap()
    .data;
    let mut local_bodies = 1u32.to_le_bytes().to_vec();
    local_bodies.extend(&xb);

    // CFB root-level Config-0-FeatureBodies/LocalBodies refuses mixed part and component
    let mixed_cfb = nested_compound(
        &["Contents", "swXmlContents", "Config-0-FeatureBodies"],
        &[
            (PARTITION, &partition),
            (FEATURES, &index),
            (KEYWORDS, &keys),
            ("Config-0-FeatureBodies/LocalBodies", &local_bodies),
        ],
    );
    assert!(
        Exchange::open(Inputs::new("mixed.sldprt", &mixed_cfb), Limits::default())
            .unwrap_err()
            .to_string()
            .contains("imported feature bodies")
    );
    let t = tree(&[("mixed.sldprt", STILL, false)]);
    assert!(
        resolve(
            &compound(&[(TREE, t.as_bytes())]),
            &[("mixed.sldprt", &mixed_cfb)],
        )
        .unwrap_err()
        .to_string()
        .contains("imported feature bodies")
    );

    // CFB Contents/Config-0-FeatureBodies/LocalBodies and Version 4 archive also refuse
    let mixed_nested = nested_compound(
        &[
            "Contents",
            "Contents/Config-0-FeatureBodies",
            "swXmlContents",
        ],
        &[
            (PARTITION, &partition),
            ("Contents/Config-0-FeatureBodies/LocalBodies", &local_bodies),
        ],
    );
    assert!(
        Exchange::open(
            Inputs::new("nested.sldprt", &mixed_nested),
            Limits::default()
        )
        .unwrap_err()
        .to_string()
        .contains("imported feature bodies")
    );
    let mixed_v4 = v4_archive(&[
        (PARTITION, &partition),
        ("Config-0-FeatureBodies/LocalBodies", &local_bodies),
    ]);
    assert!(
        Exchange::open(Inputs::new("v4.sldprt", &mixed_v4), Limits::default())
            .unwrap_err()
            .to_string()
            .contains("imported feature bodies")
    );

    // Empty or zero-entry LocalBodies remains valid
    for empty in [&[][..], &[0, 0, 0, 0][..]] {
        let clean = nested_compound(
            &["Contents", "swXmlContents", "Config-0-FeatureBodies"],
            &[
                (PARTITION, &partition),
                ("Config-0-FeatureBodies/LocalBodies", empty),
            ],
        );
        assert!((measure(&open(&clean), Selection::Whole).0 - 3200.).abs() < 1e-5);
    }

    // Assembly with its own non-empty LocalBodies is refused
    let asm_tree = tree(&[("plate.sldprt", STILL, false)]);
    let asm_with_bodies = nested_compound(
        &["Contents", "swXmlContents", "Config-0-FeatureBodies"],
        &[
            (TREE, asm_tree.as_bytes()),
            (RESOLVED, &declaration("moReference_c")),
            ("Config-0-FeatureBodies/LocalBodies", &local_bodies),
        ],
    );
    assert!(
        resolve(&asm_with_bodies, &[("plate.sldprt", &part)])
            .unwrap_err()
            .to_string()
            .contains("assembly-level geometry stream")
    );
}

#[test]
fn assembly_cut_check_requires_active_resolved_features_or_populated_keywords() {
    let part = editable();
    let t = tree(&[("plate.sldprt", STILL, false)]);
    let config = declaration("moAssembly_c");
    let empty_features = br#"<swSolidWorks>
        <swConfigurationList>
            <swConfiguration swName="Default" swID="0" swMostRecentConfiguration="YES"/>
        </swConfigurationList>
        <swExtFeatureList swObjCount="0"/>
    </swSolidWorks>"#;
    let read = |extra: &[(&str, &[u8])]| {
        let mut streams = vec![(TREE, t.as_bytes())];
        streams.extend_from_slice(extra);
        resolve(&compound(&streams), &[("plate.sldprt", &part)])
    };
    for (label, extra) in [
        ("Config-0 alone", &[(CONFIG, config.as_slice())][..]),
        (
            "Features alone",
            &[(FEATURES, empty_features.as_slice())][..],
        ),
        (
            "Config-0 + Features",
            &[
                (CONFIG, config.as_slice()),
                (FEATURES, empty_features.as_slice()),
            ][..],
        ),
        (
            "empty KeyWords",
            &[(KEYWORDS, b"<Keywords/>".as_slice())][..],
        ),
        (
            "inactive Config-1-ResolvedFeatures",
            &[
                (CONFIG, config.as_slice()),
                (
                    "Contents/Config-1-ResolvedFeatures",
                    declaration("moReference_c").as_slice(),
                ),
            ][..],
        ),
    ] {
        let session = read(extra).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(
            has(&session, "solidworks_assembly_features_unchecked"),
            "{label} must remain unchecked"
        );
    }

    // swFeatureType="Cut" in Features index must refuse assembly import
    let cut_features = br#"<swSolidWorks>
        <swConfigurationList>
            <swConfiguration swName="Default" swID="0" swMostRecentConfiguration="YES"/>
        </swConfigurationList>
        <swExtFeatureList>
            <swExtFeature swName="Cut1" swFeatureType="Cut"/>
        </swExtFeatureList>
    </swSolidWorks>"#;
    assert!(
        read(&[(FEATURES, cut_features.as_slice())])
            .unwrap_err()
            .to_string()
            .contains("assembly-level")
    );

    // Part history reads swFeatureType as feature kind
    let mbimport = br#"<swSolidWorks>
        <swConfigurationList>
            <swConfiguration swName="Default" swID="0" swMostRecentConfiguration="YES"/>
        </swConfigurationList>
        <swExtFeatureList>
            <swExtFeature swName="motor.step" swFeatureType="MBimport"/>
        </swExtFeatureList>
    </swSolidWorks>"#;
    let session = open(&compound(&[
        (PARTITION, &stream(&part, PARTITION)),
        (FEATURES, mbimport),
    ]));
    assert_eq!(
        session.inspect().solidworks_history[0].features[0].kind,
        "MBimport"
    );
}

#[test]
fn adversarial_near_coincident_nested_copies_hit_limit_quickly() {
    let part = editable();
    let at = |x: f64| format!("1 0 0 0 0 1 0 0 0 0 1 0 {x:e} 0 0 1");
    let (zero, mid, far) = (at(0.), at(0.8e-9), at(1.6e-9));
    let n = 1024usize;
    let (e, a) = (n / 4, n / 2);
    let places: Vec<_> = (0..n).map(|i| if i < e { &mid } else { &zero }).collect();
    let saved: Vec<_> = (0..n)
        .map(|i| if i < e + a { &zero } else { &far })
        .collect();
    let build_sub = |coords: &[&String]| {
        let refs: String = coords
            .iter()
            .enumerate()
            .map(|(i, p)| format!(r#"<swReference id="{i}" swModelRef="m0" swTransform="{p}"/>"#))
            .collect();
        let base = tree(&[("plate.sldprt", STILL, false)]);
        let (h, r) = base.split_once("<swReference").unwrap();
        let r = r.split_once("/>").unwrap().1;
        compound(&[(TREE, format!("{h}{refs}{r}").as_bytes())])
    };
    let build_root = |coords: &[&String]| {
        let refs: String = coords
            .iter()
            .enumerate()
            .map(|(i, p)| format!(r#"<swReference id="{i}" swModelRef="pin" swTransform="{p}"/>"#))
            .collect();
        let xml = tree(&[("sub.sldasm", STILL, false)])
            .replace(
                "</swHeader>",
                r#"<swFile id="child" swDocType="PART" swPath="plate.sldprt"/></swHeader>"#,
            )
            .replace(
                r#"swConfigurationName="Default"/>"#,
                &format!(r#"swConfigurationName="Default">{refs}</swModel><swModel id="pin" swFileRef="child"/>"#),
            );
        compound(&[(TREE, xml.as_bytes())])
    };
    let sub = build_sub(&saved);
    let root = build_root(&places);
    let err = resolve(&root, &[("plate.sldprt", &part), ("sub.sldasm", &sub)]).unwrap_err();
    assert!(
        matches!(
            err,
            ExchangeError::InvalidSource {
                reason: Refusal::LimitExceeded,
                ..
            }
        ),
        "expected LimitExceeded, got {err}"
    );

    // Identical multisets of 1024 copies pass in linear time via the exact fast path
    let exact_root = build_root(&saved);
    let session = resolve(
        &exact_root,
        &[("plate.sldprt", &part), ("sub.sldasm", &sub)],
    )
    .unwrap();
    assert_eq!(session.inspect().occurrences.known, n);
}

#[test]
fn unsupported_partition_schema_names_the_schema() {
    let mut header = b"PS\0\0".to_vec();
    let title = b": TRANSMIT FILE (partition) created by modeller version 3700100";
    header.extend((title.len() as u16).to_be_bytes());
    header.extend(title);
    let schema = b"SCH_3710200_37102_13006";
    header.extend((schema.len() as u32).to_be_bytes());
    header.extend(schema);
    header.extend([0, 2, 0, 0, 0, 0]);
    let bytes = compound(&[(PARTITION, &header)]);
    let err = Exchange::open(Inputs::new("newer.sldprt", &bytes), Limits::default())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("unsupported partition schema SCH_3710200_37102_13006"),
        "{err}"
    );
}

#[test]
fn a_lost_face_color_only_affects_its_own_solidworks_body() {
    use feruscad_files::write_parasolid_xt;

    let red = plate().painted().with_color("#ff0000".parse().unwrap());
    let blue = plate().painted().with_color("#0000ff".parse().unwrap());
    let group = ParasolidAssembly::Group {
        name: ParasolidName::new("plates").unwrap(),
        children: vec![
            (
                Placement::STILL,
                ParasolidAssembly::part("red", &red).unwrap(),
            ),
            (
                Placement::shift(v3(24., 0., 0.)).unwrap(),
                ParasolidAssembly::part("blue", &blue).unwrap(),
            ),
        ],
    };
    let text = write_parasolid_xt(&group, ParasolidSchema::V13006)
        .unwrap()
        .data;
    let raw = text[text.find("T51 : TRANSMIT").unwrap()..].replace('\n', "");
    // only the first face has an invalid RGB value
    let (before, after) = raw.split_once("83 3 ").unwrap();
    let (value, rest) = after.split_once(" 1 0 0 ").unwrap();
    let input = format!("{before}83 3 {value} 1 0 -0.1 {rest}");
    let session = open(&compound(&[(PARTITION, input.as_bytes())]));
    let inv = session.inspect();
    assert_eq!(inv.items.len(), 2);
    let id = |name| &inv.items.iter().find(|i| i.name == name).unwrap().id;
    let losses: Vec<_> = inv
        .transfers
        .iter()
        .filter(|t| t.reason == "parasolid_color_lost")
        .map(|t| &t.item)
        .collect();
    assert_eq!(losses, [id("red")]);
    for target in [Target::Step, Target::Glb] {
        let plan = session
            .plan(
                session.select(Selection::Whole).unwrap(),
                target,
                Policy::Standard,
            )
            .unwrap();
        let done = plan.execute(&mut Vec::new(), |_| {}).unwrap();
        let report = serde_json::to_value(done.report()).unwrap();
        let preserved: Vec<_> = report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["property"] == "color" && t["outcome"] == "preserved")
            .map(|t| t["item"].as_str().unwrap())
            .collect();
        assert_eq!(preserved, [id("blue").as_str()]);
    }
}
