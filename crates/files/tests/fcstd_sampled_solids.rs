//! Check the saved FreeCAD document as well as the export report.
mod sampled_solids;
use feruscad_files::parametric::terms::{Cells, Positive};
use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use feruscad_kernel::v2;
use sampled_solids::key;
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn plate() -> PlannedPart {
    let mm = Formula::mm;
    let center = key("center");
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            width: mm(8.),
            height: mm(6.),
            center,
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap();
    PlannedPart::single(
        key("plate"),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                sketch,
                on: PlannedPlane::xy_offset(mm(20.)),
                height: Formula::of(&key("height")),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn check(name: &str, kind: &str, mixed: bool) {
    let recipes = sampled_solids::model();
    let recipe = recipes
        .parts()
        .iter()
        .find(|p| p.name == key(name))
        .unwrap();
    let mut own = recipe.first_recipe().unwrap().clone();
    let sample = || {
        Cells(PlannedSampling::Across {
            cells: Formula::number(8.),
            padding: None,
        })
    };
    let mm = Formula::mm;
    if let SolidOp::Voxel { sampling, .. } = &mut own.first {
        *sampling = sample();
    }
    if let [(_, SolidEdit::Lattice { wall, sampling, .. })] = own.then.as_mut_slice() {
        *wall = Positive(mm(2.));
        *sampling = sample();
    }
    let step = if own.then.is_empty() { "stock" } else { "edit" };
    let mut parts = vec![];
    if mixed {
        parts.push(plate());
    }
    parts.push(PlannedPart::from_steps(
        key(name),
        own.name,
        own.first,
        own.then,
    ));
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parts,
            parameters: Parameters::new(vec![(key(name), mm(1.)), (key("height"), mm(4.))])
                .unwrap(),
            outputs: vec![PlannedOutput {
                name: key("native"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let built = model.rebuild().unwrap();
    let write = |mode| built.write_with_history(&key("native"), mode);
    assert!(matches!(
        write(HistoryMode::Strict), Err(OutputError::History(why))
        if why.starts_with(name) && why.contains("checked fixed solid")
    ));
    let output = write(HistoryMode::AllowFixed).unwrap_or_else(|e| panic!("{kind}: {e}"));
    for (what, item) in [
        (IntentKind::Geometry, name.to_owned()),
        (IntentKind::Features, format!("{name} / {step}")),
    ] {
        assert!(output.transfers.iter().any(|t| t.what == what
            && t.outcome == Outcome::Fixed
            && t.why.starts_with(&item)
            && t.why.contains("checked fixed solid")));
    }
    let mut zip = ZipArchive::new(Cursor::new(&output.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(xml.contains(&format!(
        "{name} / {step} ({kind}) requires a checked fixed solid"
    )));
    let doc = read_fcstd(&output.bytes).unwrap();
    if mixed {
        assert!(
            doc.objects
                .iter()
                .any(|o| o.kind == "Sketcher::SketchObject")
        );
        assert!(xml.contains("Parameters.p_height"));
        assert!(
            !output
                .transfers
                .iter()
                .any(|t| t.why.starts_with("plate / pad") && t.outcome.is_loss())
        );
    }
    for part in built.parts() {
        let object_kind = if part.name == key(name) {
            "Part::Feature"
        } else {
            "PartDesign::Pad"
        };
        let object = doc.objects.iter().find(|o| o.kind == object_kind).unwrap();
        if object_kind == "PartDesign::Pad" {
            // Ordinary editable pads are recomputed by FreeCAD on open.
            assert!(matches!(object.cache, FcstdCache::Unrecomputed));
            continue;
        }
        let FcstdCache::Solids(solids) = &object.cache else {
            panic!("missing {object_kind} cache")
        };
        let [got] = solids.as_slice() else {
            panic!("expected one solid")
        };
        let expected = &part.single_body().unwrap().solid;
        assert!((got.volume() - expected.volume()).abs() <= expected.volume() * 1e-7);
        assert!(got.bounds().low.distance_to(expected.bounds().low) < 1e-6);
        assert!(got.bounds().high.distance_to(expected.bounds().high) < 1e-6);
    }
}

#[test]
fn kernel_shapes() {
    for (name, kind) in [
        ("poly", "Polyhedron"),
        ("hull", "PointHull"),
        ("terrain", "Relief"),
        ("join", "Voxel"),
        ("lattice", "Lattice"),
    ] {
        check(name, kind, false);
    }
}

#[test]
fn stock_edits() {
    for (name, kind) in [
        ("shell", "AnyShell"),
        ("simplify", "Simplify"),
        ("carve", "ReliefCut"),
    ] {
        check(name, kind, false);
    }
}

#[test]
fn fixed_recipe_keeps_neighbor_editable() {
    check("poly", "Polyhedron", true);
}
