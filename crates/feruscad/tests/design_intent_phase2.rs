//! The SDK keeps design intent separate from evaluation and permission to export

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use feruscad::{
    Across, ArtifactId, Blend, Clearance, Color, ConstructionClass, ConstructionNode, Design,
    Direction, Drill, EdgeFinish, Exceptions, FaceName, Filament, FileUnit, HeightMap, History,
    Implicit, Input, InputValue, LatticeSurface, Loop, MeshFile, Move, OperationKind, Origin, Part,
    PartFit, Plane, Point3, Printer, RadiusAt, ReferenceChange, Requirement, Resize, RigidGroup,
    Sampling, Solid, Texture, TextureSpan, Volume, degrees, edges, faces, features, mm,
    write_stl_text,
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn plate() -> Solid {
    Solid::block(mm(60.), mm(40.), mm(10.), Point3::ORIGIN).unwrap()
}

fn drilled() -> Solid {
    plate()
        .drill(Drill::through(at(10., 0., 5.), -Direction::Z, mm(3.)))
        .unwrap()
}

fn design(solid: &Solid, printer: &Printer) -> Design {
    Design::new(
        printer,
        vec![Part::new("plate", solid).unwrap()],
        vec![],
        vec![],
    )
    .unwrap()
}

fn sdk_sources(dir: &Path, sources: &mut String) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sdk_sources(&path, sources);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = fs::read_to_string(&path).unwrap();
            let compact: String = text.split_whitespace().collect();
            for bypass in [
                "Solid::fixed(",
                "Solid::recorded(",
                "Self::fixed(",
                "Self::recorded(",
            ] {
                assert!(
                    !compact.contains(bypass),
                    "{} uses {bypass}",
                    path.display()
                );
            }
            sources.push_str(&text);
        }
    }
}

#[test]
fn every_operation_has_a_unique_tag_and_a_producer() {
    let mut sources = String::new();
    sdk_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut sources,
    );
    let tokens: HashSet<_> = sources
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .collect();
    let mut names = HashSet::new();
    for &op in OperationKind::ALL {
        assert!(names.insert(op.name()), "duplicate tag for {op:?}");
        assert!(
            ["Source", "Transform", "OperationKind"]
                .iter()
                .any(|owner| tokens.contains(format!("{owner}::{op:?}").as_str())),
            "no SDK producer for {op:?}"
        );
    }
    assert!(names.contains("drill") && names.contains("shell") && names.contains("import"));
}

#[test]
fn direct_edits_and_transformers_keep_the_drill() {
    use OperationKind as Op;
    let cut = drilled();
    let top = cut.find_face(&faces().facing(Direction::Z)).unwrap();
    let right = cut.find_face(&faces().facing(Direction::X)).unwrap();
    let vertical = cut.find_edges(&edges().along(Direction::Z)).unwrap();
    let hole = cut.find_feature(&features().holes()).unwrap();
    let made = [
        (Op::Shell, cut.shell(&top, mm(1.))),
        (Op::Stretch, cut.stretched_at(&right, mm(2.))),
        (Op::Fillet, cut.fillet(&vertical, mm(1.))),
        (Op::Chamfer, cut.chamfer(&vertical, mm(1.))),
        (Op::PushFaces, cut.push_faces(&top, mm(1.))),
        (Op::MoveFeature, cut.move_feature(&hole, at(-2., 0., 0.))),
        (
            Op::VoxelOffset,
            cut.voxel_offset(mm(1.), Sampling::STANDARD),
        ),
        (
            Op::Move,
            cut.moved(Move::stretch(2., 1., 1., Point3::ORIGIN)),
        ),
        (Op::Simplify, cut.simplified()),
        (
            Op::Split,
            Ok(cut.halved(Plane::ground()).unwrap().front.unwrap()),
        ),
    ];
    for (op, result) in made {
        let solid = result.unwrap_or_else(|e| panic!("{op:?}: {e}"));
        let node = solid.construction();
        assert_eq!(node.class(), ConstructionClass::Opaque);
        assert_eq!(node.operation(), Some(op));
        assert_eq!(
            node.parent().unwrap().reference(),
            cut.construction().reference()
        );
        if let ConstructionNode::Operation(record) = node {
            assert_eq!(record.parents()[0].definition, cut.definition_id());
            assert!(!record.reason.is_empty());
        }
    }
    let round = cut.fillet(&vertical, mm(1.)).unwrap();
    let feature = round.find_features(&features().rounds()).unwrap().remove(0);
    let sharp = round.change_edge(&feature, EdgeFinish::Sharp).unwrap();
    assert_eq!(sharp.construction().operation(), Some(Op::ChangeEdge));
    assert_eq!(
        sharp.construction().parent().unwrap().operation(),
        Some(Op::Fillet)
    );
}

#[test]
fn painted_tags_keep_both_the_current_faces_and_the_drill() {
    let cut = drilled();
    let top = cut.find_face(&faces().facing(Direction::Z)).unwrap();
    let painted = cut.painted().with_tag(&top, "seat").unwrap();
    let tagged = painted.solid();
    assert_eq!(tagged.face_names(), ["seat"]);
    assert_eq!(
        tagged.construction().reference(),
        cut.construction().reference()
    );
    assert_eq!(tagged.geometry_id(), cut.geometry_id());
    assert_ne!(tagged.definition_id(), cut.definition_id());
    let moved = painted.moved(at(0., 0., 1.)).unwrap().solid();
    let ConstructionNode::Operation(record) = moved.construction() else {
        panic!("missing move")
    };
    assert_eq!(record.parents()[0].definition, tagged.definition_id());
}

#[test]
fn every_boolean_operand_contributes_its_definition() {
    let through = drilled();
    let blind = plate()
        .drill(Drill::blind(
            at(10., 0., 5.),
            -Direction::Z,
            mm(3.),
            mm(11.),
        ))
        .unwrap();
    let shifted = |s: &Solid| s.painted().moved(at(0., 50., 0.)).unwrap().solid();
    assert_eq!(
        shifted(&through).geometry_id(),
        shifted(&blind).geometry_id()
    );
    assert_ne!(
        shifted(&through).definition_id(),
        shifted(&blind).definition_id()
    );
    let together = |s: &Solid| Solid::hull(&[plate(), shifted(s)]).unwrap();
    let a = together(&through);
    let b = together(&blind);
    assert_eq!(a.geometry_id(), b.geometry_id());
    assert_ne!(a.definition_id(), b.definition_id());
    assert_ne!(
        design(&a, &Printer::unmeasured()).definition_id(),
        design(&b, &Printer::unmeasured()).definition_id()
    );
    let parents: Vec<_> = a.construction().parents().collect();
    assert_eq!(parents.len(), 2);
    assert_eq!(
        parents[1].parent().unwrap().operation(),
        Some(OperationKind::Drill)
    );
    let joined = through
        .painted()
        .join(&shifted(&blind).painted())
        .unwrap()
        .solid();
    assert_eq!(joined.construction().parents().count(), 2);
    assert_eq!(
        joined.construction().reference(),
        Some(ReferenceChange::Merged)
    );
}

#[test]
fn opaque_dependencies_compact_and_drop_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut s = drilled();
            for _ in 0..405 {
                s = s.moved(at(1., 0., 0.)).unwrap();
            }
            let links: Vec<_> =
                std::iter::successors(Some(s.construction()), |n| n.parent()).collect();
            assert_eq!(links.len(), 6);
            assert!(matches!(
                links.last(),
                Some(ConstructionNode::Checkpoint(_))
            ));
            drop(s);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn geometry_ignores_flat_seams_and_construction() {
    let whole = Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN).unwrap();
    let half = |x| Solid::block(mm(10.), mm(20.), mm(10.), at(x, 0., 0.)).unwrap();
    let joined = half(-5.).join(&half(5.)).unwrap();
    for angle in [0., 15., 30., 45., 90., 57.41] {
        let by = Move::turn(degrees(angle), Direction::Z);
        let moved = whole.moved(by).unwrap();
        let split = joined.moved(by).unwrap();
        assert_eq!(moved.geometry_id(), split.geometry_id(), "angle {angle}");
        let placed = Part::new("plate", &joined).unwrap().with_place(by).unwrap();
        let placed = Design::new(&Printer::unmeasured(), vec![placed], vec![], vec![])
            .unwrap()
            .document();
        assert_eq!(placed.geometry()[0].placed.id, moved.geometry_id());
    }
    let thicker = whole.resized(Resize::z(mm(10.000001))).unwrap();
    assert_ne!(whole.geometry_id(), thicker.geometry_id());
    assert_ne!(whole.definition_id(), joined.definition_id());
    let a = design(&whole, &Printer::unmeasured());
    let b = design(&joined, &Printer::unmeasured());
    assert_eq!(a.geometry_id(), b.geometry_id());
    assert_ne!(a.definition_id(), b.definition_id());
    assert_eq!(
        a.check_inputs_id(&Exceptions::none()),
        b.check_inputs_id(&Exceptions::none())
    );
    let named = whole.named("stock").unwrap();
    assert_eq!(named.geometry_id(), whole.geometry_id());
    assert_ne!(named.definition_id(), whole.definition_id());
}

#[test]
fn typed_input_intent_survives_equal_legacy_text() {
    let base = design(&plate(), &Printer::unmeasured());
    let input = Input::new("count", InputValue::Count(1));
    let count = base.clone().with_inputs(vec![input.clone()]);
    let default = base.clone().with_inputs(vec![input.as_default()]);
    let label = base.with_inputs(vec![Input::new("count", InputValue::Text("1".into()))]);
    for changed in [default, label] {
        assert_eq!(count.digest(), changed.digest());
        assert_ne!(count.definition_id(), changed.definition_id());
        assert_eq!(count.geometry_id(), changed.geometry_id());
        assert_eq!(
            count.check_inputs_id(&Exceptions::none()),
            changed.check_inputs_id(&Exceptions::none())
        );
    }
}

#[test]
fn verification_and_artifact_bindings_do_not_follow_an_edit() {
    let cut = drilled();
    let printer = Printer::unmeasured();
    let old = design(&cut, &printer);
    let verified = old.clone().verify(&Exceptions::none()).unwrap();
    let id = verified.identity();
    assert_eq!(id.definition, old.definition_id());
    assert_eq!(id.check_inputs, old.check_inputs_id(&Exceptions::none()));
    let custom = printer.clone().with_nozzle(mm(0.5)).unwrap();
    let other = design(&cut, &custom).verify(&Exceptions::none()).unwrap();
    let exceptions = Exceptions::if_there(["unused"]);
    let exempt = old.clone().verify(&exceptions).unwrap();
    let once = Exceptions::if_there(["a", "b"]);
    let twice = Exceptions::if_there(["b", "a", "a"]);
    assert_eq!(old.check_inputs_id(&once), old.check_inputs_id(&twice));
    assert_eq!(
        old.clone().verify(&twice).unwrap().identity().check_inputs,
        old.check_inputs_id(&once)
    );
    assert_eq!(exempt.identity().definition, id.definition);
    assert_eq!(exempt.digest(), verified.digest());
    for changed in [&other, &exempt] {
        assert_eq!(changed.geometry_id(), id.geometry);
        assert_ne!(changed.check_inputs_id(), id.check_inputs);
        assert_ne!(changed.identity(), id);
    }
    let mut bytes = write_stl_text(std::slice::from_ref(&cut), "plate")
        .unwrap()
        .into_bytes();
    let binding = verified.bind_artifact(&bytes);
    assert_eq!(binding.artifact, ArtifactId::of(&bytes));
    assert!(binding.matches(&bytes, id));
    assert!(!binding.matches(&bytes, other.identity()));
    bytes[0] ^= 1;
    assert!(!binding.matches(&bytes, id));
    let hole = cut.find_feature(&features().holes()).unwrap();
    let edited = design(&cut.resize_feature(&hole, mm(4.)).unwrap(), &printer);
    assert_ne!(edited.definition_id(), id.definition);
    assert_ne!(edited.geometry_id(), id.geometry);
    assert_eq!(edited.check_inputs_id(&Exceptions::none()), id.check_inputs);
    assert_eq!(verified.identity(), id);
}

#[test]
fn the_document_links_a_resized_drill_to_placed_geometry() {
    let cut = drilled();
    let hole = cut.find_feature(&features().holes()).unwrap();
    let resized = cut.resize_feature(&hole, mm(4.)).unwrap();
    let filament = Filament::new(1, "PLA", Color::rgb(0, 0, 255)).unwrap();
    let a = Part::new("base", &resized)
        .unwrap()
        .with_filament(&filament)
        .unwrap();
    let b = Part::new("lid", &plate())
        .unwrap()
        .with_place(at(0., 0., 11.))
        .unwrap();
    let fit = PartFit::clearance(&a, &b, Clearance::new(mm(1.)).unwrap()).unwrap();
    let rule = Requirement::volume_at_most(&a, Volume::mm3(24000.)).unwrap();
    let pair = RigidGroup::of("pair", [&a, &b], []).unwrap();
    let assembly = Design::new(&Printer::unmeasured(), vec![a, b], vec![fit], vec![rule])
        .unwrap()
        .with_inputs(vec![Input::new(
            "radius",
            InputValue::Quantity(mm(4.).into()),
        )])
        .with_rigid_group(&pair)
        .unwrap();
    let verified = assembly.clone().verify(&Exceptions::none()).unwrap();
    for doc in [assembly.document(), verified.document()] {
        let intent = doc.intent();
        assert_eq!(intent.inputs[0].name(), "radius");
        assert_eq!(intent.printer.digest(), assembly.printer().digest());
        assert_eq!(intent.fits[0].parts()[1].as_str(), "lid");
        assert_eq!(intent.requirements[0].part().unwrap().as_str(), "base");
        assert_eq!(intent.rigid_groups[0].name().as_str(), "pair");
        assert_eq!(intent.bodies[0].filaments, std::slice::from_ref(&filament));
        let stock = &doc.construction()[0];
        assert_eq!(stock.key, intent.bodies[0].key);
        assert_eq!(stock.node.origin(), Origin::Authored);
        assert_eq!(stock.node.reference(), cut.construction().reference());
        let history: &History = &stock.history;
        assert!(history.is_described());
        let ConstructionNode::Replayable(drill) = &stock.node else {
            panic!("missing drill")
        };
        assert_eq!(drill.radius, mm(4.));
        let base = &doc.geometry()[0];
        assert_eq!(base.key, stock.key);
        assert_eq!(base.nominal.id, resized.geometry_id());
        assert_eq!(base.nominal.triangles, resized.triangle_count());
        assert_eq!(base.nominal.faces, 7);
        let lid = &doc.geometry()[1];
        assert_eq!(lid.nominal.bounds.center(), Point3::ORIGIN);
        assert_eq!(lid.placed.bounds.center(), at(0., 0., 11.));
        assert_ne!(lid.nominal.id, lid.placed.id);
    }
}

#[test]
fn imported_and_source_stock_remain_distinct() {
    let s = Solid::cylinder(mm(4.), mm(10.), Point3::ORIGIN).unwrap();
    assert_eq!(s.construction().class(), ConstructionClass::SourceRequired);
    let text = write_stl_text(&[s], "post").unwrap();
    let file = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter).unwrap();
    let imported = file.solid().unwrap();
    assert_eq!(imported.construction().origin(), Origin::Imported);
    assert_eq!(imported.construction().class(), ConstructionClass::Imported);
    assert_eq!(
        imported.construction().operation(),
        Some(OperationKind::Import)
    );
    let pushed = imported.moved(at(2., 0., 0.)).unwrap();
    assert_eq!(
        pushed.construction().parent().unwrap().origin(),
        Origin::Imported
    );
}

#[test]
fn touching_shells_are_distinct_from_a_fused_peg() {
    let base = Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN).unwrap();
    let peg = |height, z| Solid::block(mm(6.), mm(6.), mm(height), at(0., 0., z)).unwrap();
    let fused = base.join(&peg(5., 7.5)).unwrap();
    let far = base.join(&peg(4., 8.)).unwrap();
    let plane = Plane::facing(at(0., 0., 6.), Direction::Z).unwrap();
    let bottom = far
        .find_face(&faces().facing(-Direction::Z).on_plane(plane))
        .unwrap();
    let touching = far.push_faces(&bottom, mm(1.)).unwrap();
    assert_eq!((fused.surface_count(), touching.surface_count()), (1, 2));
    assert!((fused.area().in_mm2() - 1720.).abs() < 1e-9);
    assert!((touching.area().in_mm2() - 1792.).abs() < 1e-9);
    assert_ne!(fused.geometry_id(), touching.geometry_id());
    let a = design(&fused, &Printer::unmeasured());
    let b = design(&touching, &Printer::unmeasured());
    let checks = Exceptions::none();
    assert_eq!(a.check_inputs_id(&checks), b.check_inputs_id(&checks));
    assert_ne!(a.geometry_id(), b.geometry_id());
    assert!(a.verify(&checks).is_ok());
    assert!(b.verify(&checks).is_err());
}

#[test]
fn shared_construction_debug_stops_at_parent_ids() {
    let mut solid = plate();
    for _ in 0..18 {
        solid = solid.common(&solid).unwrap();
    }
    let shown = format!("{:?}", solid.construction());
    assert_eq!(shown.matches("OperationParent").count(), 2);
    assert!(shown.contains("DefinitionId") && shown.len() < 2048);
}

#[test]
fn named_triangles_match_individual_selections_and_edits_invalidate_the_cache() {
    let stock = plate().named("stock").unwrap();
    let original = stock.definition_id();
    let top = stock.find_faces(&faces().facing(Direction::Z)).unwrap();
    let bottom = stock.find_faces(&faces().facing(-Direction::Z)).unwrap();
    let a = stock.with_faces_named("seat", &top).unwrap();
    let b = stock.with_faces_named("seat", &bottom).unwrap();
    assert_ne!(a.definition_id(), b.definition_id());
    assert_ne!(a.definition_id(), original);
    assert_eq!(original, stock.definition_id());
    let mesh = a.kernel();
    let names = mesh.named_triangles();
    assert_eq!(names.len(), 2);
    for (name, triangles) in names {
        let selected = mesh.choose_named(&FaceName::feature(&name)).unwrap();
        assert_eq!(triangles, selected.triangles_on(mesh).unwrap());
    }
}

#[track_caller]
fn check_operation(output: &Solid, kind: OperationKind, inputs: &[&Solid]) {
    let node = output.construction();
    assert_eq!(node.operation(), Some(kind));
    assert_eq!(node.parents().count(), inputs.len());
    if inputs.is_empty() {
        assert_eq!(node.class(), ConstructionClass::SourceRequired);
        return;
    }
    let ConstructionNode::Operation(record) = node else {
        panic!("lost {kind:?} inputs")
    };
    for (parent, input) in record.parents().iter().zip(inputs) {
        assert_eq!(parent.definition, input.definition_id());
        assert_eq!(
            parent.construction.operation(),
            input.construction().operation()
        );
    }
}

#[test]
fn grid_operations_record_each_operand_and_the_sampling_instruction() {
    use OperationKind as Op;
    let a = Solid::block(mm(12.), mm(10.), mm(8.), Point3::ORIGIN).unwrap();
    let b = Solid::block(mm(8.), mm(14.), mm(4.), Point3::ORIGIN).unwrap();
    let grid = Sampling::cell(mm(0.25)).unwrap();
    for (kind, made) in [
        (Op::VoxelJoin, a.voxel_join(&b, grid)),
        (Op::VoxelCommon, a.voxel_common(&b, grid)),
        (Op::VoxelCut, a.voxel_cut(&b, grid)),
        (Op::Join, a.join(&b)),
        (Op::Common, a.common(&b)),
        (Op::Cut, a.cut(&b)),
        (Op::Hull, Solid::hull(&[a.clone(), b.clone()])),
        (Op::Minkowski, a.grown_by(&b)),
    ] {
        check_operation(&made.unwrap(), kind, &[&a, &b]);
    }
    let hollow = a.voxel_shell(mm(1.5), grid).unwrap();
    check_operation(&hollow, Op::VoxelShell, &[&a]);
    let across = a
        .voxel_shell(mm(1.5), Sampling::across(48).unwrap())
        .unwrap();
    assert_eq!(hollow.geometry_id(), across.geometry_id());
    assert_ne!(hollow.definition_id(), across.definition_id());
    let part = Solid::block(mm(20.), mm(16.), mm(12.), Point3::ORIGIN).unwrap();
    let lattice = Implicit::lattice(LatticeSurface::Gyroid, mm(8.), mm(1.)).unwrap();
    let cells = Sampling::cell(mm(0.4)).unwrap();
    check_operation(
        &part.latticed(&lattice, cells).unwrap(),
        Op::Lattice,
        &[&part],
    );
    check_operation(
        &part.infilled(&lattice, mm(1.2), cells).unwrap(),
        Op::Infill,
        &[&part],
    );
    let post = Solid::cylinder(mm(5.), mm(10.), Point3::ORIGIN).unwrap();
    let base = Solid::block(mm(30.), mm(30.), mm(4.), Point3::ORIGIN).unwrap();
    check_operation(&post, Op::Cylinder, &[]);
    check_operation(
        &base.blend(&post, &Blend::of(mm(2.))).unwrap(),
        Op::Blend,
        &[&base, &post],
    );
}

#[test]
fn operation_settings_count_even_when_the_surface_does_not_change() {
    use OperationKind as Op;
    let stock = plate().named("stock").unwrap();
    let x = stock.resized(Resize::x(mm(60.))).unwrap();
    let z = stock.resized(Resize::z(mm(10.))).unwrap();
    check_operation(&x, Op::Resize, &[&stock]);
    assert_eq!(x.geometry_id(), z.geometry_id());
    assert_ne!(x.definition_id(), z.definition_id());
    let name = FaceName::feature("stock");
    let top = stock.named_faces(&name.end()).unwrap();
    let front = stock.named_edges(&name.end(), &name.side(0, 4)).unwrap();
    let back = stock.named_edges(&name.end(), &name.side(2, 4)).unwrap();
    let zero = |edge| stock.fillet_each(&[(edge, mm(0.))]).unwrap();
    let a = zero(front.clone());
    let b = zero(back);
    check_operation(&a, Op::FilletEach, &[&stock]);
    assert_eq!(a.geometry_id(), b.geometry_id());
    assert_ne!(a.definition_id(), b.definition_id());
    let stops = [
        RadiusAt {
            part: 0.,
            radius: mm(1.),
        },
        RadiusAt {
            part: 1.,
            radius: mm(4.),
        },
    ];
    check_operation(
        &stock.fillet_varying(&front, &stops).unwrap(),
        Op::VaryingFillet,
        &[&stock],
    );
    check_operation(
        &stock
            .chamfer_from(&front, &top, mm(4.), Across::Far(mm(2.)))
            .unwrap(),
        Op::UnevenChamfer,
        &[&stock],
    );
    let halves = stock.halved(Plane::ground()).unwrap();
    let (a, b) = (halves.front.unwrap(), halves.back.unwrap());
    check_operation(&a, Op::Split, &[&stock]);
    let (ConstructionNode::Operation(left), ConstructionNode::Operation(right)) =
        (a.construction(), b.construction())
    else {
        panic!("missing cut")
    };
    assert!(std::sync::Arc::ptr_eq(left, right));
}

#[test]
fn face_details_keep_their_producer_and_source() {
    use OperationKind as Op;
    let part = Solid::cylinder(mm(15.), mm(20.), Point3::ORIGIN).unwrap();
    let front = part.skin_at(at(0., -15., 10.), Direction::Z).unwrap();
    let map = HeightMap::new(&[[1., 1.], [1., 1.]]).unwrap();
    let patch = Texture {
        fade: mm(2.),
        ..Texture::new(TextureSpan::Width(mm(10.)), mm(10.))
    };
    let texture = |options| part.raised_texture(&map, &front, options).unwrap().solid;
    let a = texture(patch);
    let b = texture(Texture {
        most_triangles: patch.most_triangles + 1,
        ..patch
    });
    check_operation(&a, Op::Texture, &[&part]);
    assert_eq!(a.geometry_id(), b.geometry_id());
    assert_ne!(a.definition_id(), b.definition_id());
    let label = Loop::rectangle(mm(8.), mm(4.)).unwrap().drawing();
    let bore = Solid::cylinder(mm(13.), mm(30.), at(0., 0., -5.)).unwrap();
    let tube = part.cut(&bore).unwrap();
    let on = tube.skin_at(at(0., -15., 10.), Direction::Z).unwrap();
    for (kind, made) in [
        (Op::Raised, tube.raised(&label, &on, mm(1.))),
        (Op::Engraved, tube.engraved(&label, &on, mm(1.))),
        (Op::Pierced, tube.pierced(&label, &on)),
    ] {
        check_operation(&made.unwrap(), kind, &[&tube]);
    }
    check_operation(&label.extrude(mm(3.)).unwrap(), Op::Extrude, &[]);
    check_operation(
        &Solid::sphere(mm(2.), Point3::ORIGIN).unwrap(),
        Op::Sphere,
        &[],
    );
}
