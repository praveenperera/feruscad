//! Author, edit and reopen a plate without an installed CAD application
#![cfg(feature = "solidworks")]

use cfb::CompoundFile;
use feruscad_exchange::{
    Origin, Outcome,
    SolidworksEditability::{CheckedFixedSolid, CheckedIntermediateSolid, EditableHistory},
    SolidworksExport, SolidworksExportError, write_solidworks, write_solidworks_fixed,
};
use feruscad_files::{
    parametric::{
        Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
        ModelParts, Parameters, ParametricModel, PlannedFeature, PlannedLoop, PlannedPart,
        PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch, Purpose,
        Status, StepOrigin, Support, Work,
    },
    parasolid::read_parasolid,
};
use feruscad_kernel::{
    BoxPosition, FaceName, ORIGIN, Placement, PlaneName, RoundOptions, Solid, Surface, Tolerance,
    block, cylinder, v2, v3,
};
use flate2::read::ZlibDecoder;
use std::{
    collections::BTreeSet,
    f64::consts::PI,
    io::{Cursor, Read},
};
pub(crate) fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

/// A rectangle from a given corner of the sketch, with its corners `a` to `d`
fn rectangle(width: Formula, depth: Formula, x: f64, y: f64) -> PlannedSketch {
    let level = |a, b| PlannedRule::Horizontal {
        a: key(a),
        b: key(b),
    };
    let upright = |a, b| PlannedRule::Vertical {
        a: key(a),
        b: key(b),
    };
    let long = |a, b, length| PlannedRule::Distance {
        a: key(a),
        b: key(b),
        length,
    };
    let corners = [
        ("a", 0.0, 0.0),
        ("b", 9.0, 0.0),
        ("c", 9.0, 9.0),
        ("d", 0.0, 9.0),
    ];
    PlannedSketch::new(
        corners
            .map(|(name, dx, dy)| point(name, x + dx, y + dy))
            .to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: Formula::mm(x),
                y: Formula::mm(y),
            },
            level("a", "b"),
            upright("b", "c"),
            level("d", "c"),
            upright("a", "d"),
            long("a", "b", width),
            long("a", "d", depth),
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        Vec::new(),
    )
    .unwrap()
}

fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![point("m", 0.0, 0.0)],
        vec![PlannedRule::At {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        Vec::new(),
    )
    .unwrap()
}

fn pad(name: &str, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

fn later(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn stock() -> FirstFeature {
    pad(
        "stock",
        rectangle(of("width"), of("depth"), 0., 0.),
        of("thick"),
    )
}

fn model(first: FirstFeature, then: Vec<PlannedFeature>) -> ParametricModel {
    with_parameters(first, then, vec![])
}

fn with_parameters(
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    extra: Vec<(Key, Formula)>,
) -> ParametricModel {
    let mut parameters = vec![
        (key("width"), Formula::mm(60.)),
        (key("half"), of("width") / 2.),
        (key("depth"), Formula::mm(40.)),
        (key("thick"), Formula::mm(10.)),
        (key("fillet"), Formula::mm(3.)),
        (key("pitch"), Formula::mm(14.)),
    ];
    parameters.extend(extra);
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(parameters).unwrap(),
            parts: vec![PlannedPart::single(key("plate"), first, then)],
            requirements: vec![PlannedRequirement {
                name: key("clearance"),
                purpose: Purpose::Functional,
                reason: "corner clearance".into(),
                check: Check::Formula {
                    left: of("fillet"),
                    limit: Limit::AtMost,
                    right: Formula::mm(3.5),
                },
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn pocket(name: &str, sketch: PlannedSketch, depth: Depth) -> PlannedFeature {
    later(
        name,
        Work::Pocket {
            on: Support::Face(face("stock").end()),
            sketch,
            depth,
        },
    )
}

fn corner() -> Vec<EdgeName> {
    vec![EdgeName([
        face("stock").side(1, 4),
        face("stock").side(2, 4),
    ])]
}

fn through() -> PlannedFeature {
    pocket(
        "bore",
        circle(of("half"), Formula::mm(20.), Formula::mm(3.)),
        Depth::Through,
    )
}

fn plate() -> ParametricModel {
    model(
        stock(),
        vec![
            later(
                "rounded",
                Work::Round {
                    edges: corner(),
                    radius: of("fillet"),
                },
            ),
            through(),
            pocket(
                "blind",
                circle(Formula::mm(12.), Formula::mm(20.), Formula::mm(2.)),
                Depth::Blind(Formula::mm(4.)),
            ),
        ],
    )
}

fn save(label: &str, export: &SolidworksExport) {
    if let Some(dir) = std::env::var_os("SOLIDWORKS_SAMPLES") {
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{label}.SLDPRT")),
            &export.bytes,
        )
        .unwrap();
    }
}

fn stream(out: &SolidworksExport, name: &str) -> Vec<u8> {
    let mut file = CompoundFile::open_strict(Cursor::new(&out.bytes)).unwrap();
    let mut bytes = vec![];
    file.open_stream(name)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn body(out: &SolidworksExport) -> Solid {
    let section = stream(out, "Contents/Config-0-Partition");
    let mut bytes = vec![];
    ZlibDecoder::new(&section[28..])
        .read_to_end(&mut bytes)
        .unwrap();
    let n = u16::from_be_bytes(bytes[4..6].try_into().unwrap()) as usize;
    let mut xb = b"PS\0\0\0\x33: TRANSMIT FILE created by modeller version 1300000".to_vec();
    xb.extend(&bytes[6 + n..6 + n + 25]);
    let records = &bytes[6 + n + 25..];
    if records.starts_with(&[0, 101]) {
        // the partition world has one body, which is the root in neutral XB
        xb.extend([0, 74, 0, 0, 0, 1, 0, 2, 0, 0, 0, 1, 0, 1]);
        xb.extend(&records[8..10]);
        xb.extend(&records[29..]);
    } else {
        xb.extend(records)
    }
    let mut part = read_parasolid(&xb).unwrap();
    assert_eq!(part.bodies.len(), 1);
    part.bodies.remove(0).solid
}

fn check_plate(label: &str, model: &ParametricModel, w: f64, t: f64, r: f64) {
    let built = model.rebuild().unwrap();
    let status = built.model().status(&key("clearance")).unwrap();
    assert_eq!(matches!(status, Status::Failed { .. }), r > 3.5);
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    assert_eq!(
        out.native_validation,
        "0 native SOLIDWORKS runs — unverified in SOLIDWORKS"
    );
    save(label, &out);
    let config = stream(&out, "Contents/Config-0");
    for equation in [
        format!("\"width\" = {w}mm"),
        format!("\"thick\" = {t}mm"),
        format!("\"fillet\" = {r}mm"),
        "\"half\" = \"width\" / 2".into(),
        "\"D2@Sketch2\" = \"half\"".into(),
        "\"D1@Fillet1\" = \"fillet\"".into(),
        "\"D1@Boss-Extrude1\" = \"thick\"".into(),
    ] {
        assert!(contains(&config, &wide(&equation)), "{equation}");
    }
    let tree = stream(&out, "Contents/Config-0-ResolvedFeatures");
    for (step, exported) in [
        ("stock", "Boss-Extrude1"),
        ("rounded", "Fillet1"),
        ("bore", "Cut-Extrude1"),
        ("blind", "Cut-Extrude2"),
    ] {
        assert!(out.transfers.iter().any(|t| t.item == step
            && t.property == "feature"
            && t.consequence.as_deref() == Some(exported)));
        assert!(contains(&tree, &wide(exported)));
    }
    let keywords = String::from_utf8(stream(&out, "swXmlContents/KeyWords")[1..].to_vec()).unwrap();
    for class in ["moEdgeRef_c", "moEndSpec_c", "moExtrusion_c", "moICE_c"] {
        assert!(contains(&tree, class.as_bytes()), "{class}");
    }
    for (name, size) in [
        ("Sketch2", w / 2.),
        ("Fillet1", r),
        ("Boss-Extrude1", t),
        ("Cut-Extrude2", 4.),
    ] {
        let entry = keywords
            .split_once(&format!("Name=\"{name}\""))
            .unwrap()
            .1
            .split("</")
            .take(3)
            .collect::<String>();
        assert!(entry.contains(&format!(">{size}mm")), "{entry}");
        assert!(contains(&tree, &(size / 1000.).to_le_bytes()));
    }
    let first = keywords
        .split_once("Name=\"Cut-Extrude1\"")
        .unwrap()
        .1
        .split("</Extrusion>")
        .next()
        .unwrap();
    assert!(!first.contains("<Dimension"));
    let position = |name: &str| {
        let needle = wide(name);
        tree.windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    let (through, blind) = (position("Cut-Extrude1"), position("Cut-Extrude2"));
    assert!(position("Fillet1") < through);
    let mut end_spec = [0u8; 24];
    end_spec[2] = 1;
    end_spec[16] = 1;
    assert!(contains(&tree[through..blind], &end_spec));
    end_spec[16] = 0;
    assert!(contains(&tree[blind..], &end_spec));
    assert!(contains(&tree[blind..], &0.004_f64.to_le_bytes()));
    let solid = body(&out);
    assert!((solid.bounds().high - v3(w, 40., t)).len() < 1e-7);
    let topology = solid.topology().unwrap();
    let mut holes = 0;
    let mut corners = 0;
    let mut exact = w * 40. * t;
    for f in topology.faces().iter() {
        if let Surface::Cylinder {
            axis,
            radius,
            hollow,
        } = f.surface()
        {
            let p = axis.through;
            let h = f.bounds().size().z;
            assert!(f.is_exact());
            if hollow {
                holes += 1;
                let (x, depth) = if (radius - 3.).abs() < 1e-8 {
                    (w / 2., t)
                } else {
                    assert!((radius - 2.).abs() < 1e-8);
                    (12., 4.)
                };
                assert!(
                    (p.x - x).abs() < 1e-8 && (p.y - 20.).abs() < 1e-8 && (h - depth).abs() < 1e-8
                );
                exact -= PI * radius * radius * h;
            } else {
                corners += 1;
                assert!(
                    (radius - r).abs() < 1e-8
                        && (p.x - w + r).abs() < 1e-8
                        && (p.y - 40. + r).abs() < 1e-8
                );
                exact -= (1. - PI / 4.) * radius * radius * h;
            }
        }
    }
    assert_eq!((holes, corners), (2, 1));
    let volume = (w * 40. - (1. - PI / 4.) * r * r - 9. * PI) * t - 16. * PI;
    assert!((exact - volume).abs() < 1e-7);
    assert!(
        (solid.volume() - volume).abs() < volume * 0.0005,
        "{} vs {volume}",
        solid.volume()
    );
    for z in [0.01, t / 2., t - 0.01] {
        assert!(!solid.contains(v3(w / 2., 20., z)));
        assert!(solid.contains(v3(w / 2. + 3.01, 20., z)));
    }
    assert!(!solid.contains(v3(12., 20., t - 3.999)));
    assert!(solid.contains(v3(12., 20., t - 4.001)));
    assert!(!solid.contains(v3(w - 0.1, 39.9, t / 2.)));
    assert!(out.transfers.iter().any(|tr| tr.item == "clearance"
        && tr.outcome == Outcome::Invalidated
        && (tr.reason == "source_requirement_failed") == (r > 3.5)));
}

#[test]
fn edit_rebuild_and_reopen() {
    let initial = plate();
    check_plate("initial", &initial, 60., 10., 3.);
    let wide = initial
        .with_parameter(&key("width"), Formula::mm(72.))
        .unwrap();
    check_plate("wide", &wide, 72., 10., 3.);
    let thick = wide
        .with_parameter(&key("thick"), Formula::mm(14.))
        .unwrap();
    check_plate("thick", &thick, 72., 14., 3.);
    let rebuilt = thick.rebuild().unwrap();
    let changed = rebuilt
        .model()
        .with_parameter(&key("fillet"), Formula::mm(4.))
        .unwrap();
    assert!(matches!(
        changed.status(&key("clearance")),
        Ok(Status::Invalidated { .. })
    ));
    check_plate("radius", &changed, 72., 14., 4.);
}

#[test]
fn placed_fixed_body() {
    let solid = block(v3(60., 40., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
    let shift = v3(3., -6., 0.);
    let out = write_solidworks_fixed("Block", &solid, Placement::shift(shift).unwrap()).unwrap();
    save("placed", &out);
    let got = body(&out);
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!((got.bounds().low - shift).len() < 1e-8);
    assert!((got.volume() - 24000.).abs() < 1e-7);
}

#[test]
fn chamfer_and_blind_rectangular_pocket() {
    let cut = pocket(
        "slot",
        rectangle(Formula::mm(8.), Formula::mm(6.), 10., 9.),
        Depth::Blind(Formula::mm(4.)),
    );
    let bevel = later(
        "bevel",
        Work::Chamfer {
            edges: corner(),
            size: Formula::mm(2.),
        },
    );
    let built = model(stock(), vec![cut, bevel]).rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    save("chamfer", &out);
    let got = body(&out);
    assert_eq!(out.editability, EditableHistory);
    assert!(contains(
        &stream(&out, "Contents/Config-0-ResolvedFeatures"),
        &wide("Chamfer1")
    ));
    assert!((got.volume() - 23788.).abs() < 1e-5);
    assert!(!got.contains(v3(14., 11., 7.)));
    assert!(got.contains(v3(14., 11., 5.)));
}

#[test]
fn infer_grid_from_symbolic_increments_only() {
    let mut then = Vec::new();
    for j in 0..2 {
        for i in 0..2 {
            let at = |k| {
                if k == 0 {
                    Formula::mm(10.)
                } else {
                    Formula::mm(10.) + of("pitch")
                }
            };
            then.push(pocket(
                &format!("hole{i}{j}"),
                circle(at(i), at(j), Formula::mm(2.)),
                Depth::Through,
            ));
        }
    }
    let built = model(stock(), then).rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    save("grid", &out);
    assert_eq!(
        out.transfers
            .iter()
            .filter(|t| t.property == "pattern" && t.origin == Origin::Inferred)
            .count(),
        3
    );
    assert!(contains(
        &stream(&out, "Contents/Config-0-ResolvedFeatures"),
        b"moLPattern_c"
    ));
    let got = body(&out);
    for x in [10., 24.] {
        for y in [10., 24.] {
            assert!(!got.contains(v3(x, y, 5.)));
        }
    }
    assert!((got.volume() - (24000. - 160. * PI)).abs() < 5.);
}

#[test]
fn store_unsupported_step_and_replay_only_on_a_unique_face() {
    let base = pad(
        "stock",
        rectangle(of("width").abs(), of("depth"), 0., 0.),
        of("thick"),
    );
    let built = model(base, vec![through()]).rebuild().unwrap();
    let refused = write_solidworks(&built, &key("plate"), HistoryMode::Strict);
    assert!(
        matches!(refused,Err(SolidworksExportError::StrictHistoryRefused{reasons,..}) if reasons.iter().any(|r|r.item=="stock" && r.outcome==Outcome::Unsupported))
    );
    let out = write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    save("replay", &out);
    assert_eq!(out.editability, CheckedIntermediateSolid);
    let config = stream(&out, "Contents/Config-0");
    for (name, outcome) in [
        ("width", Outcome::Translated),
        ("half", Outcome::Translated),
        ("depth", Outcome::Invalidated),
        ("thick", Outcome::Invalidated),
        ("pitch", Outcome::Unsupported),
    ] {
        assert!(
            out.transfers
                .iter()
                .any(|t| t.item == name && t.property == "parameter" && t.outcome == outcome)
        );
        assert_eq!(
            contains(&config, &wide(&format!("\"{name}\" = "))),
            outcome == Outcome::Translated
        );
    }
    assert!(
        out.transfers
            .iter()
            .any(|t| t.origin == Origin::Inferred && t.property == "support")
    );
    assert!(
        out.transfers
            .iter()
            .any(|t| t.outcome == Outcome::Invalidated && t.property == "dependency")
    );
    let tree = stream(&out, "Contents/Config-0-ResolvedFeatures");
    assert!(contains(&tree, b"moBaseBody_c") && contains(&tree, b"moICE_c"));
    assert!(!contains(&tree, b"moExtrusion_c"));
    assert!(!body(&out).contains(v3(30., 20., 5.)));
}

#[test]
fn no_editable_suffix_keeps_the_final_exact_body() {
    let raised = later(
        "raised",
        Work::Pad {
            on: Support::Face(face("stock").end()),
            sketch: rectangle(Formula::mm(10.), Formula::mm(8.), 10., 10.),
            height: Formula::mm(5.),
        },
    );
    let built = model(stock(), vec![raised]).rebuild().unwrap();
    assert!(
        matches!(write_solidworks(&built,&key("plate"),HistoryMode::Strict),Err(SolidworksExportError::StrictHistoryRefused{reasons,..}) if reasons.iter().any(|r|r.item=="raised"))
    );
    let out = write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    save("fallback", &out);
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(
        out.transfers
            .iter()
            .any(|t| t.item == "width" && t.outcome == Outcome::Invalidated)
    );
    assert!((body(&out).volume() - 24400.).abs() < 1e-7);
    assert!(!contains(&stream(&out, "Contents/Config-0"), b"moRelMgr_c"));
}

#[test]
fn exact_cylinder_stays_round() {
    for (r, tolerance) in [
        (5., Tolerance::STANDARD),
        (5., Tolerance::new(0.1, 30.).unwrap()),
        (100., Tolerance::new(1., 45.).unwrap()),
    ] {
        let boss = cylinder(
            r,
            12.,
            RoundOptions {
                tolerance,
                ..Default::default()
            },
        )
        .unwrap();
        let out = write_solidworks_fixed("Pin", &boss, Placement::STILL).unwrap();
        assert_eq!(out.editability, CheckedFixedSolid);
        let pin = body(&out);
        assert!(pin.topology().unwrap().faces().iter().any(|f| f.is_exact()
            && matches!(f.surface(),Surface::Cylinder{radius,axis,..}
                if (radius-r).abs()<1e-9 && axis.through.x.abs()<1e-9 && axis.through.y.abs()<1e-9)));
        assert!((pin.bounds().size().z - 12.).abs() < 1e-9);
    }
}

#[test]
fn refuse_multiple_bodies_and_unknown_keys() {
    let block = block(v3(10., 10., 10.), BoxPosition::Corner(ORIGIN)).unwrap();
    let other = block
        .moved(Placement::shift(v3(20., 0., 0.)).unwrap().map())
        .unwrap();
    let pair = block.union(&other).unwrap();
    assert!(matches!(
        write_solidworks_fixed("Two", &pair, Placement::STILL),
        Err(SolidworksExportError::Encoding(_))
    ));
    assert!(
        matches!(write_solidworks(&plate().rebuild().unwrap(), &key("other"),HistoryMode::AllowFixed),Err(SolidworksExportError::UnknownPart(id)) if id==key("other"))
    );
}

#[test]
fn captured_coordinates_and_offset_follow_the_pad() {
    let w = of("width");
    let h = Formula::mm(40.);
    let template = rectangle(w.clone(), h.clone(), 0., 0.);
    let l = of("half") - w.clone() / 2.;
    let r = of("half") + w / 2.;
    let b = Formula::mm(20.) - h.clone() / 2.;
    let t = Formula::mm(20.) + h / 2.;
    let mut rules = vec![];
    for (point, x, y) in [
        ("a", l.clone(), b.clone()),
        ("b", r.clone(), b),
        ("c", r, t.clone()),
        ("d", l, t),
    ] {
        rules.push(PlannedRule::Coordinates {
            point: key(point),
            x,
            y,
        });
    }
    rules.extend_from_slice(&template.rules()[1..]);
    let sketch = PlannedSketch::new(
        template.points().to_vec(),
        rules,
        template.outline().clone(),
        vec![],
    )
    .unwrap();
    let make = |name, x| {
        later(
            name,
            Work::Pocket {
                on: Support::Plane(PlannedPlane::xy_offset(of("thick"))),
                sketch: circle(x, Formula::mm(20.), of("fillet")),
                depth: Depth::Blind(of("thick") / 2.),
            },
        )
    };
    let initial = model(
        pad("stock", sketch, of("thick")),
        vec![
            make("first", of("half")),
            make("next", of("half") + of("pitch")),
        ],
    );
    let changed = initial
        .with_parameter(&key("pitch"), Formula::mm(18.))
        .unwrap()
        .rebuild()
        .unwrap();
    let out = write_solidworks(&changed, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let config = stream(&out, "Contents/Config-0");
    assert!(contains(&config, &wide("\"D3@LPattern1\" = \"pitch\"")));
    assert!(contains(&config, &wide("\"D1@Sketch2\" = \"fillet\" * 2")));
    let got = body(&out);
    assert!(got.contains(v3(48., 20., 4.99)));
    assert!(!got.contains(v3(48., 20., 5.01)));
    assert!(got.contains(v3(44., 20., 7.)));
    save("row", &out);
}

fn separate_holes(count: i32) -> Vec<PlannedFeature> {
    let mut steps = Vec::new();
    for i in 0..count {
        steps.push(pocket(
            &format!("hole{i}"),
            circle(
                Formula::mm(3. + 5. * f64::from(i % 10)),
                Formula::mm(3. + 4. * f64::from(i / 10)),
                Formula::mm(0.8 + 0.002 * f64::from(i)),
            ),
            Depth::Through,
        ));
    }
    steps
}

#[test]
fn raised_pad_after_eighty_holes_skips_replay() {
    let mut steps = separate_holes(80);
    steps.push(later(
        "raised",
        Work::Pad {
            on: Support::Face(face("stock").end()),
            sketch: rectangle(Formula::mm(6.), Formula::mm(8.), 52., 10.),
            height: Formula::mm(5.),
        },
    ));
    let built = model(stock(), steps).rebuild().unwrap();
    let start = std::time::Instant::now();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
    let elapsed = start.elapsed();
    eprintln!("80 holes and raised pad export took {elapsed:?}");
    assert_eq!(out.editability, CheckedFixedSolid);
    let got = body(&out);
    assert!(got.contains(v3(55., 14., 12.)));
    assert!(!got.contains(v3(48., 31., 5.)));
}

#[test]
fn thin_walls_around_round_holes_keep_history() {
    for (side, height, diameter) in [
        (10., 10., 6.),
        (10., 10., 8.),
        (10., 10., 9.),
        (10., 10., 9.6),
        (10., 10., 9.9),
        (4., 4., 3.8),
        (60., 10., 58.),
        (60., 10., 59.6),
    ] {
        let center = side / 2.;
        let base = pad(
            "stock",
            rectangle(Formula::mm(side), Formula::mm(side), 0., 0.),
            Formula::mm(height),
        );
        let hole = pocket(
            "hole",
            circle(
                Formula::mm(center),
                Formula::mm(center),
                Formula::mm(diameter / 2.),
            ),
            Depth::Through,
        );
        let built = model(base, vec![hole]).rebuild().unwrap();
        let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        if diameter == 6. {
            save("small", &out);
        }
        let got = body(&out);
        let topology = got.topology().unwrap();
        assert!(topology.faces().iter().any(|f| {
            matches!(f.surface(), Surface::Cylinder { axis, radius, hollow: true }
                if (axis.through.x - center).abs() < 1e-8
                    && (axis.through.y - center).abs() < 1e-8
                    && (radius * 2. - diameter).abs() < 1e-8
                    && (f.bounds().size().z - height).abs() < 1e-8)
        }));
    }
}

#[test]
fn decreasing_spacing_keeps_separate_cuts() {
    for (mut x, pitch, increment) in [
        (Formula::mm(45.), 14., Formula::mm(-14.)),
        (of("x"), 14., Formula::mm(-14.)),
        (of("x"), -14., of("pitch")),
        (of("x"), 14., -of("pitch")),
    ] {
        let mut steps = vec![];
        for name in ["first", "second", "third"] {
            steps.push(pocket(
                name,
                circle(x.clone(), Formula::mm(20.), Formula::mm(2.)),
                Depth::Through,
            ));
            x = x + increment.clone();
        }
        let built = with_parameters(stock(), steps, vec![(key("x"), Formula::mm(45.))])
            .with_parameter(&key("pitch"), Formula::mm(pitch))
            .unwrap()
            .rebuild()
            .unwrap();
        let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        let tree = stream(&out, "Contents/Config-0-ResolvedFeatures");
        assert!(!contains(&tree, b"moLPattern_c"));
        assert!(contains(&tree, &wide("Cut-Extrude3")));
        let got = body(&out);
        for x in [45., 31., 17.] {
            assert!(!got.contains(v3(x, 20., 5.)));
            assert!(got.contains(v3(x + 2.01, 20., 5.)));
        }
    }
}

#[test]
fn decreasing_grid_height_keeps_both_positive_rows() {
    let mut steps = vec![];
    let start = Formula::mm(28.);
    for y in [start.clone(), start + -of("pitch")] {
        for x in [Formula::mm(10.), Formula::mm(10.) + of("pitch")] {
            steps.push(pocket(
                &format!("hole{}", steps.len()),
                circle(x, y.clone(), Formula::mm(2.)),
                Depth::Through,
            ));
        }
    }
    let built = model(stock(), steps).rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    assert_eq!(
        out.transfers
            .iter()
            .filter(|t| t.property == "pattern")
            .count(),
        2
    );
    let got = body(&out);
    for x in [10., 24.] {
        for y in [28., 14.] {
            assert!(!got.contains(v3(x, y, 5.)));
        }
    }
}

#[test]
fn only_reachable_parameters_become_equations() {
    let base = pad(
        "stock",
        rectangle(of("width"), of("depth"), 0., 0.),
        of("height"),
    );
    let built = with_parameters(
        base,
        vec![],
        vec![
            (key("draft"), Formula::degrees(3.)),
            (key("area"), of("width") * of("depth")),
            (key("big"), of("width").max(of("depth"))),
            (key("unused"), Formula::number(2.).max(Formula::number(3.))),
            (key("height"), of("unit") * of("factor")),
            (key("unit"), Formula::mm(2.).max(Formula::mm(3.))),
            (key("factor"), Formula::number(2.).max(Formula::number(3.))),
        ],
    )
    .rebuild()
    .unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let config = stream(&out, "Contents/Config-0");
    for name in ["draft", "area", "big", "unused", "half", "thick"] {
        assert!(!contains(&config, &wide(&format!("\"{name}\" = "))));
        assert!(out.transfers.iter().any(|t| t.item == name
            && t.property == "parameter"
            && t.outcome == Outcome::Unsupported
            && t.reason == "not_used_by_part"));
    }
    let mut rest = config.as_slice();
    for eq in [
        "\"unit\" = 3mm",
        "\"factor\" = 3",
        "\"height\" = \"unit\" * \"factor\"",
    ] {
        let needle = wide(eq);
        let at = rest
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap();
        rest = &rest[at + needle.len()..];
    }
    assert!(!contains(&config, &wide("\"factor\" = 3mm")));
    assert!((body(&out).volume() - 21600.).abs() < 1e-6);
}

#[test]
fn rectangular_pocket_walls_follow_the_starting_cap() {
    let slot = rectangle(Formula::mm(8.), Formula::mm(6.), 10., 9.);
    let steps = vec![
        pocket("through", slot, Depth::Through),
        later(
            "lower",
            Work::Pocket {
                on: Support::Plane(PlannedPlane::canonical(PlaneName::Xy)),
                sketch: rectangle(Formula::mm(8.), Formula::mm(6.), 30., 9.),
                depth: Depth::AlongNormal(Formula::mm(4.)),
            },
        ),
    ];
    let built = model(stock(), steps).rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let got = body(&out);
    assert!(!got.contains(v3(14., 12., 9.)));
    assert!(!got.contains(v3(34., 12., 3.)));
    assert!(got.contains(v3(34., 12., 5.)));
    assert!((got.volume() - 23328.).abs() < 1e-6);
    save("rectangles", &out);
}

fn anchored_stock(x: Formula) -> FirstFeature {
    let template = rectangle(of("width"), of("depth"), 0., 0.);
    let mut rules = template.rules().to_vec();
    rules[0] = PlannedRule::At {
        point: key("a"),
        x,
        y: Formula::mm(0.),
    };
    let sketch = PlannedSketch::new(
        template.points().to_vec(),
        rules,
        template.outline().clone(),
        vec![],
    )
    .unwrap();
    pad("stock", sketch, of("thick"))
}

#[test]
fn driving_offset_is_not_a_symbolic_zero() {
    let literal = Formula::mm(5.);
    for x in [of("x0") - literal.clone(), literal.clone() - of("x0")] {
        for hole in [false, true] {
            let steps = hole
                .then(|| {
                    pocket(
                        "bore",
                        circle(
                            of("x0") + Formula::mm(20.),
                            Formula::mm(20.),
                            Formula::mm(3.),
                        ),
                        Depth::Through,
                    )
                })
                .into_iter()
                .collect();
            let built = with_parameters(
                anchored_stock(x.clone()),
                steps,
                vec![(key("x0"), literal.clone())],
            )
            .rebuild()
            .unwrap();
            assert!(
                built
                    .model()
                    .affected_by(&key("x0"))
                    .unwrap()
                    .features
                    .contains(&(key("plate"), key("plate"), key("stock")))
            );
            assert!(
                matches!(write_solidworks(&built, &key("plate"), HistoryMode::Strict),
                Err(SolidworksExportError::StrictHistoryRefused {reasons, ..})
                if reasons.iter().any(|t| t.item == "stock" && t.consequence.as_deref() == Some("stock: offset boss")))
            );
            let out = write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
            assert!(
                !out.transfers
                    .iter()
                    .any(|t| t.item == "x0" && t.reason == "not_used_by_part")
            );
            if hole {
                assert_eq!(out.editability, CheckedIntermediateSolid);
                assert!(out.transfers.iter().any(|t| t.item == "x0"
                    && t.property == "dependency"
                    && t.outcome == Outcome::Invalidated
                    && t.consequence.as_deref() == Some("No longer drives stock")));
                assert!(!body(&out).contains(v3(25., 20., 5.)));
            } else {
                assert_eq!(out.editability, CheckedFixedSolid);
                assert!(out.transfers.iter().any(|t| t.item == "x0"
                    && t.property == "parameter"
                    && t.outcome == Outcome::Invalidated));
            }
        }
    }
}

#[test]
fn derived_anchor_cancels_in_either_order() {
    for x in [of("half") - of("width") / 2., of("width") / 2. - of("half")] {
        let built = model(anchored_stock(x), vec![]).rebuild().unwrap();
        let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
        assert!(out.transfers.iter().any(|t| t.item == "half"
            && t.property == "parameter"
            && t.reason == "untranslated_dependency"
            && t.outcome == Outcome::Invalidated));
        assert!((body(&out).volume() - 24000.).abs() < 1e-6);
        // a new independent value breaks the identity even at the same coordinates
        let independent = built
            .model()
            .with_parameter(&key("half"), Formula::mm(30.))
            .unwrap()
            .rebuild()
            .unwrap();
        assert!(matches!(
            write_solidworks(&independent, &key("plate"), HistoryMode::Strict),
            Err(SolidworksExportError::StrictHistoryRefused { reasons, .. })
                if reasons.iter().any(|t| t.consequence.as_deref() == Some("stock: offset boss"))
        ));
    }
}

#[test]
fn bottom_face_rectangle_and_direct_fixed_export_report_no_history() {
    let slot = later(
        "slot",
        Work::Pocket {
            on: Support::Face(face("stock").start()),
            sketch: rectangle(Formula::mm(8.), Formula::mm(6.), 10., -15.),
            depth: Depth::Blind(Formula::mm(4.)),
        },
    );
    let built = model(stock(), vec![slot]).rebuild().unwrap();
    let part = &built
        .part(&key("plate"))
        .unwrap()
        .single_body()
        .unwrap()
        .solid;
    for out in [
        write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap(),
        write_solidworks_fixed("plate", part, Placement::STILL).unwrap(),
    ] {
        assert_eq!(out.editability, CheckedFixedSolid);
        assert!(out.transfers.iter().any(|t| t.property == "solid"
            && t.reason == "exact_fixed_body"
            && t.outcome == Outcome::Preserved));
        let history: Vec<_> = out
            .transfers
            .iter()
            .filter(|t| t.property == "history")
            .map(|t| (t.outcome, t.reason))
            .collect();
        assert_eq!(history, [(Outcome::Unsupported, "no_feature_history")]);
        assert!((body(&out).volume() - 23808.).abs() < 1e-6);
    }
}

#[test]
fn equations_define_every_input_before_use() {
    let base = pad(
        "stock",
        rectangle(of("w2"), of("depth"), 0., 0.),
        of("thick"),
    );
    let built = with_parameters(
        base,
        vec![],
        vec![(key("w2"), (of("width") + of("depth")) / 2.)],
    )
    .rebuild()
    .unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    let config = stream(&out, "Contents/Config-0");
    let mut defined = BTreeSet::new();
    for (i, header) in config.windows(4).enumerate() {
        if !header.starts_with(&[255, 254, 255]) {
            continue;
        }
        let bytes = &config[i + 4..i + 4 + 2 * usize::from(header[3])];
        let line = String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&b| u16::from_le_bytes(b))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        if let Some((name, rhs)) = line.split_once(" = ") {
            for symbol in rhs.split('"').skip(1).step_by(2) {
                assert!(defined.contains(symbol), "{symbol} missing before {line}");
            }
            assert!(defined.insert(name.trim_matches('"').to_owned()));
        }
    }
    assert_eq!(defined.len(), 8);
    assert!(contains(&config, &wide("\"w2\" = \"Intermediate0\" / 2")));
    assert!(contains(
        &config,
        &wide("\"Intermediate0\" = \"width\" + \"depth\"")
    ));
    assert!((body(&out).bounds().high.x - 50.).abs() < 1e-8);
}

fn little_word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

#[test]
fn separate_cuts_keep_feature_and_body_ids_disjoint() {
    let built = model(stock(), separate_holes(75)).rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let tree = stream(&out, "Contents/Config-0-ResolvedFeatures");
    let config = stream(&out, "Contents/Config-0");
    let mut features = BTreeSet::new();
    let mut rest = tree.as_slice();
    for i in 1..=76 {
        let feature = if i == 1 {
            "Boss-Extrude1".into()
        } else {
            format!("Cut-Extrude{}", i - 1)
        };
        for name in [format!("Sketch{i}"), feature] {
            let mut text = vec![255, 254, 255, name.len() as u8];
            text.extend(wide(&name));
            let pos = rest.windows(text.len()).position(|w| w == text).unwrap();
            rest = &rest[pos + text.len()..];
            assert!(features.insert(little_word(&rest[8..])));
        }
    }
    assert_eq!(features.len(), 152);
    let first = little_word(&config[config.len() - 12..]);
    for id in first..first + 76 {
        assert!(!features.contains(&id), "body {id} is also a feature");
        let mut unit = vec![2, 0, 0, 0, 0, 0, 0];
        unit.extend(id.to_le_bytes().repeat(2));
        assert!(
            contains(if id == first + 75 { &config } else { &tree }, &unit),
            "missing body {id}"
        );
    }
    assert_eq!(body(&out).topology().unwrap().faces().len(), 81);
}

fn finish_corner(at: usize, round: bool) -> PlannedFeature {
    let edges = vec![EdgeName(
        [at, (at + 1) % 4].map(|i| face("stock").side(i, 4)),
    )];
    if round {
        later(
            "rounded",
            Work::Round {
                edges,
                radius: of("fillet"),
            },
        )
    } else {
        later(
            "bevel",
            Work::Chamfer {
                edges,
                size: Formula::mm(2.),
            },
        )
    }
}

#[test]
fn finished_corner_then_hole_uses_the_adjacent_faces() {
    for at in 0..4 {
        for round in [true, false] {
            let built = model(stock(), vec![finish_corner(at, round), through()])
                .rebuild()
                .unwrap();
            let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
            assert_eq!(out.editability, EditableHistory);
            if at == 3 && round {
                save("left-fillet-hole", &out);
            }
            let tree = stream(&out, "Contents/Config-0-ResolvedFeatures");
            // the boss has ID 65 and the finish has ID 66. The caps have two local words
            let front = if at == 3 { (66, 1) } else { (65, 1) };
            let back = if at == 2 { (66, 1) } else { (65, 3) };
            let mut matches = 0;
            for (i, bytes) in tree.windows(12).enumerate() {
                if little_word(bytes) != 65
                    || little_word(&bytes[4..]) != 1_735_689_665
                    || little_word(&bytes[8..]) != 4
                {
                    continue;
                }
                // skip the class references, null pointer and document handle between faces
                let adjacent = |offset| {
                    (
                        little_word(&tree[i + offset..]),
                        little_word(&tree[i + offset + 8..]),
                    )
                };
                if adjacent(20) == (65, 0) && adjacent(64) == (65, 1) {
                    assert_eq!(adjacent(44), front);
                    assert_eq!(adjacent(88), back);
                    matches += 1;
                }
            }
            assert_eq!(matches, 2, "cut target and retained wall for corner {at}");
            assert!(!body(&out).contains(v3(30., 20., 5.)));
        }
    }
}

#[test]
fn separate_corner_finishes_require_fallback() {
    for round in [true, false] {
        let mut second = finish_corner(1, round);
        second.name = key("second");
        let built = model(stock(), vec![finish_corner(3, true), second])
            .rebuild()
            .unwrap();
        assert!(matches!(
            write_solidworks(&built, &key("plate"), HistoryMode::Strict),
            Err(SolidworksExportError::StrictHistoryRefused { .. })
        ));
        let out = write_solidworks(&built, &key("plate"), HistoryMode::AllowFixed).unwrap();
        assert_eq!(out.editability, CheckedFixedSolid);
    }
}

#[test]
fn fixed_solid_does_not_request_rebuild() {
    let built = plate().rebuild().unwrap();
    let editable = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    let editable_xml = String::from_utf8(stream(&editable, "swXmlContents/Features")).unwrap();
    assert!(editable_xml.contains("swConfigurationNeedsUpdate=\"YES\""));

    let fixed = write_solidworks_fixed(
        "plate",
        &built
            .part(&key("plate"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid,
        Placement::STILL,
    )
    .unwrap();
    let fixed_xml = String::from_utf8(stream(&fixed, "swXmlContents/Features")).unwrap();
    assert!(fixed_xml.contains("swConfigurationNeedsUpdate=\"NO\""));

    let bad = model(
        stock(),
        vec![later(
            "raised",
            Work::Pad {
                on: Support::Face(face("stock").end()),
                sketch: rectangle(Formula::mm(6.), Formula::mm(8.), 52., 10.),
                height: Formula::mm(5.),
            },
        )],
    )
    .rebuild()
    .unwrap();
    let fallback = write_solidworks(&bad, &key("plate"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(fallback.editability, CheckedFixedSolid);
    let fallback_xml = String::from_utf8(stream(&fallback, "swXmlContents/Features")).unwrap();
    assert!(fallback_xml.contains("swConfigurationNeedsUpdate=\"NO\""));
}

#[test]
fn sketch_equations_report_missing_handles() {
    let built = plate().rebuild().unwrap();
    let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let handles: Vec<_> = out
        .transfers
        .iter()
        .filter(|t| t.property == "equation_handle")
        .collect();
    assert!(!handles.is_empty());
    assert!(handles.iter().all(|t| {
        t.outcome == Outcome::Unsupported && t.reason == "sketch_dimension_handle_unknown"
    }));
}

#[test]
fn strict_refusal_names_the_failing_step() {
    let mut steps = separate_holes(20);
    let bad_x = (of("width") / 2.).max(Formula::mm(25.));
    steps.push(later(
        "bad_hole",
        Work::Pocket {
            on: Support::Face(face("stock").end()),
            sketch: circle(bad_x, Formula::mm(20.), Formula::mm(1.5)),
            depth: Depth::Through,
        },
    ));
    let built = model(stock(), steps).rebuild().unwrap();
    let Err(SolidworksExportError::StrictHistoryRefused { reasons, .. }) =
        write_solidworks(&built, &key("plate"), HistoryMode::Strict)
    else {
        panic!("expected strict refusal");
    };
    assert!(
        reasons.iter().any(|r| {
            r.consequence
                .as_deref()
                .is_some_and(|d| d.contains("bad_hole"))
        }),
        "{reasons:?}"
    );
}

#[test]
fn circular_stock_refuses_even_at_the_origin() {
    let base = pad(
        "stock",
        circle(Formula::mm(0.), Formula::mm(0.), of("thick") / 2.),
        of("thick"),
    );
    let built = model(base, vec![]).rebuild().unwrap();
    let Err(SolidworksExportError::StrictHistoryRefused { reasons, .. }) =
        write_solidworks(&built, &key("plate"), HistoryMode::Strict)
    else {
        panic!("no circular boss record")
    };
    assert!(reasons.iter().any(|t| t.item == "stock"
        && t.consequence.as_deref() == Some("stock: circular stock is unsupported (expected a rectangle with one corner at the origin)")));
}

#[test]
fn zero_offset_face_pocket_keeps_editable_history() {
    for offset in [Formula::mm(0.0), of("width") - of("width")] {
        let hole = later(
            "bore",
            Work::Pocket {
                on: Support::face_with_offset(face("stock").end(), offset),
                sketch: circle(Formula::mm(30.0), Formula::mm(20.0), Formula::mm(3.0)),
                depth: Depth::Through,
            },
        );
        let built = model(stock(), vec![hole]).rebuild().unwrap();
        let out = write_solidworks(&built, &key("plate"), HistoryMode::Strict).unwrap();
        assert_eq!(out.editability, EditableHistory);
    }

    let nonzero = later(
        "bore",
        Work::Pocket {
            on: Support::face_with_offset(face("stock").end(), Formula::mm(2.0)),
            sketch: circle(Formula::mm(30.0), Formula::mm(20.0), Formula::mm(3.0)),
            depth: Depth::Through,
        },
    );
    let built = model(stock(), vec![nonzero]).rebuild().unwrap();
    assert!(matches!(
        write_solidworks(&built, &key("plate"), HistoryMode::Strict),
        Err(SolidworksExportError::StrictHistoryRefused { .. })
    ));
}
