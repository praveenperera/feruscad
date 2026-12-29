//! Check the saved FreeCAD document as well as the export report.
mod wave2h;
use PlannedPart as P;
use feruscad_files::{FcstdCache, parametric::*, read_fcstd};
use feruscad_kernel::v2;
use std::io::{Cursor, Read};
use wave2h::key;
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
    P::single(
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
    let recipes = wave2h::model();
    let recipe = recipes
        .parts()
        .iter()
        .find(|p| p.name == key(name))
        .unwrap();
    let wave = recipe.wave2e_body().unwrap();
    let sample = || P::sampling_across(Formula::number(8.), None);
    let mm = Formula::mm;
    let shape = if let Some((a, b, _)) = wave.first.as_voxel_join() {
        P::voxel_join(a.clone(), b.clone(), sample())
    } else if let Some((base, surface, period, _, _)) = wave.first.as_lattice() {
        P::lattice(base.clone(), *surface, period.clone(), mm(2.), sample())
    } else {
        wave.first.clone()
    };
    let mut parts = vec![];
    if mixed {
        parts.push(plate());
    }
    parts.push(P::wave2e(
        key(name),
        wave.name.clone(),
        shape,
        wave.then.clone(),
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
    let step = if wave.then.is_empty() {
        "stock"
    } else {
        "edit"
    };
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
        ("poly", "polyhedron"),
        ("hull", "point_hull"),
        ("terrain", "relief"),
        ("join", "voxel_join"),
        ("lattice", "lattice"),
    ] {
        check(name, kind, false);
    }
}

#[test]
fn stock_edits() {
    for (name, kind) in [
        ("shell", "any_shell"),
        ("simplify", "simplify"),
        ("carve", "relief_cut"),
    ] {
        check(name, kind, false);
    }
}

#[test]
fn fixed_recipe_keeps_neighbor_editable() {
    check("poly", "polyhedron", true);
}
