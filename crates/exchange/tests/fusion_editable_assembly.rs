//! Writes assemblies as one archive, edits a size in it and compares every part with a fresh rebuild
#![cfg(feature = "fusion")]

#[path = "fusion_editable_assembly/mates.rs"]
mod mates;
#[path = "fusion_editable_assembly/motions.rs"]
mod motions;
#[path = "fusion_editable_assembly/worms.rs"]
mod worms;

use feruscad_exchange::{
    Exchange, FusionAssembly,
    FusionEditability::{CheckedIntermediateSolid, EditableHistory},
    FusionExportError, FusionFault, FusionOccurrence, Inputs, Limits, Outcome,
    write_fusion_assembly,
};
use feruscad_files::parametric::{
    CardinalAxis, Check, Depth, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
    ModelParts, Occurrence, OccurrenceFace, Parameters, ParametricModel, PlannedDrillHead,
    PlannedFeature, PlannedGear, PlannedGearKind, PlannedLoop, PlannedMate, PlannedMateRule,
    PlannedMechanical, PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule,
    PlannedSketch, PlannedThreadProfile, PlannedTooth, PlannedTransform, Purpose, Rebuilt,
    StepOrigin, Support, Work,
};
use std::io::{Cursor, Read, Write};

use feruscad_kernel::{FaceName, Placement, Solid, v2, v3};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn number(value: f64) -> Formula {
    Formula::number(value)
}

fn degrees(value: f64) -> Formula {
    Formula::degrees(value)
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

/// A circle around a place, which is near `near`
fn circle(at: [Formula; 2], near: [f64; 2], radius: Formula) -> PlannedSketch {
    let [x, y] = at;
    PlannedSketch::new(
        vec![point("m", near[0], near[1])],
        vec![PlannedRule::At {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        vec![],
    )
    .unwrap()
}

/// A rectangle with one corner at the origin
fn rectangle(width: Formula, depth: Formula, near: [f64; 2]) -> PlannedSketch {
    let [x, y] = near;
    let corners = [("a", 0., 0.), ("b", x, 0.), ("c", x, y), ("d", 0., y)];
    let rules = corners.map(|(name, x, y)| PlannedRule::At {
        point: key(name),
        x: if x == 0. { mm(0.) } else { width.clone() },
        y: if y == 0. { mm(0.) } else { depth.clone() },
    });
    PlannedSketch::new(
        corners.map(|(name, x, y)| point(name, x, y)).to_vec(),
        rules.to_vec(),
        PlannedLoop::Polygon(corners.map(|own| key(own.0)).to_vec()),
        vec![],
    )
    .unwrap()
}

fn pad(name: &str, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

/// A hole through the pad with a name
fn hole(name: &str, pad: &str, sketch: PlannedSketch) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Pocket {
            on: Support::Face(FaceName::feature(pad).end()),
            sketch,
            depth: Depth::Drill {
                depth: None,
                head: PlannedDrillHead::Plain,
            },
        },
        origin: StepOrigin::Authored,
    }
}

fn mechanical(name: &str, own: PlannedMechanical) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Mechanical(own),
    }
}

fn part(
    name: &str,
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    place: Option<PlannedTransform>,
) -> PlannedPart {
    let mut own = PlannedPart::single(key(name), first, then);
    own.place = place;
    own
}

fn shift(x: Formula, y: Formula, z: Formula) -> PlannedTransform {
    PlannedTransform::Translate([x, y, z])
}

fn turn(axis: CardinalAxis, angle: Formula) -> PlannedTransform {
    PlannedTransform::RotateAxis { axis, angle }
}

fn model(name: &str, sizes: &[(&str, Formula)], parts: Vec<PlannedPart>) -> ParametricModel {
    model_with(name, sizes, parts, vec![])
}

#[test]
fn nested_instances_and_couplings_have_scoped_export_losses() {
    use feruscad_exchange::{Origin, ParametricTarget, export_parametric};
    use feruscad_files::parametric::{
        AssemblyPlan, CouplingRule, NestedOccurrence, OccurrenceTarget, PlannedCoupling,
        PlannedPlacement, Subassembly,
    };
    let label = key("plate");
    let first = pad("pad", rectangle(mm(10.), mm(6.), [10., 6.]), mm(3.));
    let definition = part("plate", first, vec![], None);
    let place = |x| Placement::shift(v3(x, 0., 0.)).unwrap();
    let instance = |name, x| NestedOccurrence {
        name: key(name),
        target: OccurrenceTarget::Part(label.clone()),
        place: PlannedPlacement::Static(place(x)),
    };
    let lock = |name| PlannedCoupling {
        name: key(name),
        rule: CouplingRule::RigidGroup {
            members: vec!["left".parse().unwrap(), "right".parse().unwrap()],
        },
    };
    let module = Subassembly {
        name: key("module"),
        occurrences: vec![instance("left", 0.), instance("right", 20.)],
        mates: vec![],
        couplings: vec![lock("local_lock")],
    };
    let plan = AssemblyPlan {
        subassemblies: vec![module],
        occurrences: vec![NestedOccurrence {
            name: key("pair"),
            target: OccurrenceTarget::Subassembly(key("module")),
            place: PlannedPlacement::Static(place(100.)),
        }],
        couplings: vec![],
    };
    let flat = |name, x| Occurrence {
        name: key(name),
        part: label.clone(),
        place: place(x),
        is_held: true,
    };
    let make = |occurrences| {
        ParametricModel::new(
            key("test_pair"),
            ModelParts {
                parts: vec![definition.clone()],
                occurrences,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let pair = make(vec![flat("left", 0.), flat("right", 20.)]);
    let control = write_fusion_assembly(&pair.rebuild().unwrap(), HistoryMode::Strict).unwrap();
    assert_eq!(control.export.editability, EditableHistory);
    for model in [make(vec![]), pair.clone()] {
        let built = model
            .with_assembly(plan.clone())
            .unwrap()
            .rebuild()
            .unwrap();
        let single = export_parametric(
            &built,
            &label,
            ParametricTarget::Step,
            HistoryMode::AllowFixed,
        )
        .unwrap();
        assert!(!single.bytes.is_empty());
        for mode in [HistoryMode::Strict, HistoryMode::AllowFixed] {
            let Err(FusionExportError::AssemblyRefused(refused)) =
                write_fusion_assembly(&built, mode)
            else {
                panic!("nested placements must not disappear")
            };
            assert_eq!(refused.len(), 1);
            for ledger in [&single.transfers, &refused[0].reasons] {
                for (item, property) in [
                    ("pair", "occurrence"),
                    ("module", "subassembly"),
                    ("module/left", "occurrence"),
                    ("module/right", "occurrence"),
                    ("module/local_lock", "coupling"),
                ] {
                    assert_eq!(
                        ledger
                            .iter()
                            .filter(|t| t.item == item
                                && t.property == property
                                && t.origin == Origin::Authored
                                && t.outcome == Outcome::Unsupported)
                            .count(),
                        1,
                        "{ledger:?}"
                    );
                }
            }
        }
    }
    let coupled = pair
        .with_assembly(AssemblyPlan {
            couplings: vec![lock("pin")],
            ..Default::default()
        })
        .unwrap()
        .rebuild()
        .unwrap();
    let Err(FusionExportError::AssemblyRefused(refused)) =
        write_fusion_assembly(&coupled, HistoryMode::Strict)
    else {
        panic!("the coupling is unsupported")
    };
    assert_eq!(refused[0].reasons[0].reason, "coupling_unsupported");
    let stored = write_fusion_assembly(&coupled, HistoryMode::AllowFixed).unwrap();
    stored.check(&stored.export.bytes).unwrap();
    assert_eq!(stored.export.editability, CheckedIntermediateSolid);
    assert_eq!(
        stored
            .export
            .transfers
            .iter()
            .filter(|t| t.property == "coupling"
                && t.item == "pin"
                && t.outcome == Outcome::Unsupported)
            .count(),
        1
    );
}

/// The same with checks that every edit has to pass
fn model_with(
    name: &str,
    sizes: &[(&str, Formula)],
    parts: Vec<PlannedPart>,
    requirements: Vec<PlannedRequirement>,
) -> ParametricModel {
    let sizes = sizes.iter().map(|(name, own)| (key(name), own.clone()));
    let own = ModelParts {
        parameters: Parameters::new(sizes.collect()).unwrap(),
        parts,
        requirements,
        ..Default::default()
    };
    ParametricModel::new(key(name), own).unwrap()
}

/// Where to put files for a run of Fusion, if somebody asked for them
fn samples() -> Option<std::path::PathBuf> {
    Some(std::env::var_os("FUSION_SAMPLES")?.into())
}

/// Keeps a file for a run of Fusion, beside what the model gives now
fn save(label: &str, file: &FusionAssembly, now: &Rebuilt) {
    let Some(folder) = samples() else {
        return;
    };
    std::fs::write(folder.join(format!("{label}.f3d")), &file.export.bytes).unwrap();
    std::fs::write(folder.join(format!("{label}.expected.jsonl")), "").unwrap();
    // a part can have its last motions as its place in the file
    let sizes = now.model().parameters();
    let places: Vec<_> = match sizes.formulas().iter().next() {
        Some((name, _)) => {
            let value = sizes.value_of(&Formula::of(name)).unwrap().value;
            let found = file.edited(name.as_str(), value).unwrap();
            found.iter().map(|own| own.place).collect()
        }
        None => now.placed().iter().map(|own| own.place).collect(),
    };
    expect(label, file, None, now, (&places, FACETS));
}

/// Adds a line with the bodies of a fresh rebuild, which Fusion has to have after the same edit
fn expect(
    label: &str,
    file: &FusionAssembly,
    edit: Option<Edit>,
    fresh: &Rebuilt,
    (places, within): (&[Placement], f64),
) {
    let Some(folder) = samples() else {
        return;
    };
    let row = |own: feruscad_kernel::V3| [own.x, own.y, own.z];
    let bodies: Vec<_> = fresh
        .placed()
        .iter()
        .zip(places)
        .map(|(own, place)| {
            let solid = fresh.solid(&own.name).unwrap().unwrap();
            let bounds = solid.bounds();
            let [x, y, z, origin] = place.map().columns().map(row);
            serde_json::json!({
                "occurrence": own.name.as_str(),
                "volume_mm3": solid.volume(),
                "bounds_mm": { "low": row(bounds.low), "high": row(bounds.high) },
                "place": { "x": x, "y": y, "z": z, "origin_mm": origin },
            })
        })
        .collect();
    let edit = edit.map(|(name, value, unit)| {
        // Fusion has some names for itself, and the file says which other one it uses
        let mut renamed = file.export.transfers.iter();
        let renamed = renamed.find(|own| own.item == name && own.property == "parameter_name");
        let words = renamed.and_then(|own| own.consequence.as_deref());
        let name = words.and_then(|own| own.rsplit(' ').next()).unwrap_or(name);
        serde_json::json!({ "parameter": name, "expression": unit(value).to_string() })
    });
    let line = serde_json::json!({
        "file": format!("{label}.f3d"),
        "edit": edit,
        "components": file.components().collect::<Vec<_>>(),
        "relationships": file.relationships,
        "surfaces_within_mm": within,
        "bodies": bodies,
    });
    let path = folder.join(format!("{label}.expected.jsonl"));
    let mut out = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(out, "{line}").unwrap();
}

/// Writes a model in strict mode and checks what a reader of the format finds
fn written(label: &str, rebuilt: &Rebuilt, components: usize, driven: usize) -> FusionAssembly {
    let own = write_fusion_assembly(rebuilt, HistoryMode::Strict);
    let own = own.unwrap_or_else(|why| panic!("{label}: {why:#?}"));
    save(label, &own, rebuilt);
    assert_eq!(own.export.editability, EditableHistory, "{label}");
    assert_eq!(own.components().count(), components, "{label}");

    let name = format!("{label}.f3d");
    let session = Exchange::open(Inputs::new(&name, &own.export.bytes), Limits::default());
    let session = session.unwrap_or_else(|why| panic!("{label}: {why}"));
    let history = session.inspect().fusion_history.as_ref().unwrap();
    for (parameter, _) in rebuilt.model().parameters().formulas() {
        let mut names = history
            .parameters
            .iter()
            .filter_map(|own| own.name.as_deref());
        assert!(
            names.any(|name| name == parameter.as_str()),
            "{label}: no {parameter}"
        );
    }
    assert_eq!(history.joints.len(), driven, "{label}");
    assert!(
        history.joints.iter().all(|joint| joint.members.len() == 2),
        "{label}: {:?}",
        history.joints
    );
    for (parameter, _) in rebuilt.model().parameters().formulas() {
        let mut found = own.export.transfers.iter();
        assert!(found.any(|own| own.item == parameter.as_str()
            && own.reason == "driving_parameter"
            && own.outcome == Outcome::Translated));
    }
    own
}

/// How far any place of either surface is from the other one
fn apart(a: &Solid, b: &Solid) -> f64 {
    let mut most = 0.0_f64;
    for (own, other) in [(a, b), (b, a)] {
        let nearby = other.nearby();
        let middles = own.places().map(|[a, b, c]| (a + b + c) * (1. / 3.));
        for at in own.points().iter().copied().chain(middles) {
            most = most.max(nearby.nearest(at).distance_to(at));
        }
    }
    most
}

/// How far two places take a point that is as far from the origin as a large part reaches
fn off(a: Placement, b: Placement) -> f64 {
    let ends = [
        v3(0., 0., 0.),
        v3(100., 0., 0.),
        v3(0., 100., 0.),
        v3(0., 0., 100.),
    ];
    let apart = ends.map(|at| a.point(at).distance_to(b.point(at)));
    apart.into_iter().fold(0.0, f64::max)
}

/// Compares each occurrence with the model, whose curves may be `within` mm from those of the file
fn assert_same(label: &str, found: &[FusionOccurrence], wanted: &Rebuilt, within: f64) {
    assert_eq!(found.len(), wanted.placed().len(), "{label}");
    for (own, placed) in found.iter().zip(wanted.placed()) {
        let label = format!("{label}, {}", own.name);
        assert_eq!(own.name, placed.name, "{label}");
        let far = off(own.place, placed.place);
        assert!(far < 1e-6, "{label}: {far} mm from its place");

        let solid = wanted.solid(&placed.name).unwrap().unwrap();
        assert_same_solid(&label, &own.solid, &solid, within);
    }
}

fn assert_same_solid(label: &str, found: &Solid, solid: &Solid, within: f64) {
    let (a, b) = (found.bounds(), solid.bounds());
    assert!(
        a.low.distance_to(b.low) < 2. * within && a.high.distance_to(b.high) < 2. * within,
        "{label}: {a:?} and {b:?}"
    );
    let volumes = [found.volume(), solid.volume()];
    assert!(
        (volumes[0] - volumes[1]).abs() < within * solid.area(),
        "{label}: {volumes:?}"
    );
    assert_eq!(found.euler(), solid.euler(), "{label}");
    let far = apart(found, solid);
    assert!(far < within, "{label}: the surfaces are {far} mm apart");
}

/// A parameter, its new value and the unit of the value
type Edit = (&'static str, f64, fn(f64) -> Formula);

/// Edits one parameter in the archive of `file` and in the model, and compares all parts
fn assert_follows(
    label: &str,
    model: &ParametricModel,
    file: &FusionAssembly,
    edit: Edit,
    within: f64,
) -> Rebuilt {
    let (sample, (name, value, unit)) = (label, edit);
    let label = format!("{label}, {name} = {value}");
    let edited = model.with_parameter(&key(name), unit(value)).unwrap();
    let found = file.edited(name, value);
    let found = found.unwrap_or_else(|why| panic!("{label}: {why}"));
    let fresh = edited.rebuild().unwrap();
    assert_same(&label, &found, &fresh, within);
    let places: Vec<_> = found.iter().map(|own| own.place).collect();
    expect(sample, file, Some(edit), &fresh, (&places, within));
    fresh
}

/// How many mm the facets of a curved face may be from those of the same face elsewhere
const FACETS: f64 = 0.025;

/// The same for faces that follow the flanks of a gear
const FLANKS: f64 = 0.06;

/// A plate with a bore and a pin above it, which stands on a level that `gap` drives
fn plate_and_pin() -> ParametricModel {
    let middle = || [of("width") / 2., of("width") / 4.];
    let plate = part(
        "plate",
        pad(
            "stock",
            rectangle(of("width"), of("width") / 2., [60., 30.]),
            of("thickness"),
        ),
        vec![hole(
            "bore",
            "stock",
            circle(middle(), [30., 15.], of("width") / 10. + mm(0.2)),
        )],
        None,
    );
    let [x, y] = middle();
    let pin = part(
        "pin",
        pad(
            "shank",
            circle([mm(0.), mm(0.)], [0., 0.], of("width") / 10.),
            of("thickness") + of("gap"),
        ),
        vec![],
        Some(shift(x, y, of("gap"))),
    );
    model(
        "fixture",
        &[("width", mm(60.)), ("thickness", mm(8.)), ("gap", mm(17.))],
        vec![plate, pin],
    )
}

#[test]
fn a_pin_follows_its_plate() {
    let model = plate_and_pin();
    let now = model.rebuild().unwrap();
    let file = written("plate-pin", &now, 2, 1);
    assert_same(
        "plate-pin",
        &file.edited("width", 60.).unwrap(),
        &now,
        FACETS,
    );
    for (name, value) in [("width", 84.), ("gap", 31.), ("gap", 3.), ("thickness", 5.)] {
        assert_follows("plate-pin", &model, &file, (name, value, mm), FACETS);
    }
    let wide = file.edited("width", 84.).unwrap();
    let [_, _, _, at] = wide[1].place.map().columns();
    assert!(at.distance_to(v3(42., 21., 17.)) < 1e-9, "{at:?}");
}

/// A housing with a rod that leans in it and a collar that turns with the rod
fn housing() -> ParametricModel {
    let body = part(
        "housing",
        pad(
            "block",
            rectangle(of("spacing") * 2., of("spacing"), [48., 24.]),
            of("rod_diameter") * 2.,
        ),
        vec![hole(
            "seat",
            "block",
            circle(
                [of("spacing"), of("spacing") / 2.],
                [24., 12.],
                of("rod_diameter") / 2. + mm(0.5),
            ),
        )],
        None,
    );
    let profile = PlannedThreadProfile {
        crest: number(0.25),
        root: number(0.25),
        depth: Some(mm(1.)),
        lead_in: true,
    };
    let rod = part(
        "rod",
        mechanical(
            "thread",
            PlannedMechanical::ThreadedRod {
                on: PlannedPlane::xy(),
                diameter: of("rod_diameter"),
                pitch: mm(2.),
                length: of("spacing") * 1.5,
                clearance: mm(0.2),
                left_hand: false,
                profile,
            },
        ),
        vec![],
        Some(PlannedTransform::Compose(vec![
            turn(CardinalAxis::PosX, of("tilt")),
            shift(of("spacing"), of("spacing") / 2., mm(-3.)),
        ])),
    );
    let collar = part(
        "collar",
        pad(
            "ring",
            circle([mm(0.), mm(0.)], [0., 0.], of("rod_diameter")),
            mm(6.),
        ),
        vec![
            hole(
                "opening",
                "ring",
                circle(
                    [mm(0.), mm(0.)],
                    [0., 0.],
                    of("rod_diameter") / 2. + mm(0.3),
                ),
            ),
            hole(
                "mark",
                "ring",
                circle([of("rod_diameter") * 0.78, mm(0.)], [9.4, 0.], mm(1.)),
            ),
        ],
        Some(PlannedTransform::Compose(vec![
            turn(CardinalAxis::PosZ, of("tilt") * 3. + degrees(10.)),
            shift(mm(0.), mm(0.), of("spacing") + mm(4.)),
            turn(CardinalAxis::PosZ, degrees(-90.)),
            shift(of("spacing"), of("spacing") / 2., mm(0.)),
        ])),
    );
    model(
        "bearing",
        &[
            ("spacing", mm(24.)),
            ("rod_diameter", mm(12.)),
            ("tilt", degrees(15.)),
        ],
        vec![body, rod, collar],
    )
}

#[test]
fn a_rod_and_a_collar_follow_their_housing() {
    let model = housing();
    let now = model.rebuild().unwrap();
    let file = written("housing", &now, 3, 2);
    assert_same("housing", &file.edited("tilt", 15.).unwrap(), &now, FACETS);
    let edits: [Edit; 4] = [
        ("spacing", 33., mm),
        ("tilt", 40., degrees),
        ("tilt", -20., degrees),
        ("rod_diameter", 16., mm),
    ];
    for edit in edits {
        assert_follows("housing", &model, &file, edit, FACETS);
    }
}

/// One of the wheels of a planetary gear on the ground
fn wheel(name: &str, kind: PlannedGearKind, place: Option<PlannedTransform>) -> PlannedPart {
    let gear = PlannedGear {
        on: PlannedPlane::xy(),
        thickness: of("thickness"),
        tooth: PlannedTooth {
            backlash: mm(0.1),
            ..PlannedTooth::new(of("module"))
        },
        kind,
    };
    let first = mechanical("teeth", PlannedMechanical::Gear(Box::new(gear)));
    part(name, first, vec![], place)
}

fn planetary() -> ParametricModel {
    let external = |teeth: &str| PlannedGearKind::External {
        teeth: of(teeth),
        shift: number(0.),
    };
    let planet = |i: u32| {
        let around = degrees(360.) / of("planets") * f64::from(i);
        let place = PlannedTransform::Compose(vec![
            turn(CardinalAxis::PosZ, degrees(180.) / of("planet_teeth")),
            shift(of("center_distance"), mm(0.), mm(0.)),
            turn(CardinalAxis::PosZ, around),
        ]);
        wheel(
            &format!("planet_{}", i + 1),
            external("planet_teeth"),
            Some(place),
        )
    };
    let ring = PlannedGearKind::Internal {
        teeth: of("sun_teeth") + of("planet_teeth") * 2.,
        shift: number(0.),
        rim: of("module") * 4.,
    };
    let both = of("sun_teeth") + of("planet_teeth");
    let at_least_one = |what: &str| PlannedRequirement {
        name: key(&format!("some_{what}")),
        purpose: Purpose::Functional,
        reason: "the ring needs a planet with teeth to turn".into(),
        check: Check::Formula {
            left: of(what),
            limit: Limit::GreaterOrEqual,
            right: number(1.),
        },
    };
    model_with(
        "planetary",
        &[
            ("module", mm(1.)),
            ("sun_teeth", number(18.)),
            ("planet_teeth", number(18.)),
            ("planets", number(3.)),
            ("thickness", mm(6.)),
            ("center_distance", of("module") * both / 2.),
        ],
        vec![
            wheel("sun", external("sun_teeth"), None),
            planet(0),
            planet(1),
            planet(2),
            wheel("ring", ring, None),
        ],
        vec![at_least_one("planets"), at_least_one("planet_teeth")],
    )
}

#[test]
fn planets_follow_the_teeth_of_their_sun() {
    let model = planetary();
    let now = model.rebuild().unwrap();
    let file = written("planetary", &now, 3, 3);
    assert_eq!(
        file.components().collect::<Vec<_>>(),
        ["sun", "planet_1", "ring"]
    );
    assert_same(
        "planetary",
        &file.edited("module", 1.).unwrap(),
        &now,
        FLANKS,
    );
    let edits: [Edit; 3] = [
        ("module", 1.5, mm),
        ("sun_teeth", 24., number),
        ("thickness", 9., mm),
    ];
    for (name, value, unit) in edits {
        let fresh = assert_follows("planetary", &model, &file, (name, value, unit), FLANKS);
        let distance = match name {
            "module" => 27.,
            "sun_teeth" => 21.,
            _ => 18.,
        };
        for (i, own) in file.edited(name, value).unwrap()[1..4].iter().enumerate() {
            let [_, _, _, at] = own.place.map().columns();
            let (sin, cos) = feruscad_trig::sin_cos((i as f64 * 120.).to_radians());
            let wanted = v3(distance * cos, distance * sin, 0.);
            assert!(at.distance_to(wanted) < 1e-9, "{name}: {at:?}");
            assert_eq!(own.component, "planet_1");
        }
        assert_eq!(fresh.placed().len(), 5);
    }
}

#[test]
fn occurrences_of_one_part_keep_their_places() {
    let post = part(
        "post",
        pad(
            "shaft",
            circle([mm(0.), mm(0.)], [0., 0.], of("wide") / 2.),
            of("tall"),
        ),
        vec![],
        Some(shift(mm(0.), mm(0.), of("tall") / 2.)),
    );
    let foot = part(
        "foot",
        pad(
            "slab",
            rectangle(of("wide") * 2., of("wide"), [20., 10.]),
            mm(3.),
        ),
        vec![],
        None,
    );
    let at = |name: &str, part: &str, place: Placement| Occurrence {
        name: key(name),
        part: key(part),
        place,
        is_held: true,
    };
    let aside = Placement::shift(v3(50., 0., 0.)).unwrap();
    let turned = Placement::new(feruscad_kernel::Affine::turn_z(90.)).unwrap();
    let occurrences = vec![
        at("left_post", "post", Placement::STILL),
        at("left_foot", "foot", Placement::STILL),
        at("right_post", "post", aside),
        at("right_foot", "foot", turned.then(aside)),
    ];
    let sizes = vec![(key("wide"), mm(10.)), (key("tall"), mm(25.))];
    let own = ModelParts {
        parameters: Parameters::new(sizes).unwrap(),
        parts: vec![post, foot],
        occurrences,
        ..Default::default()
    };
    let model = ParametricModel::new(key("posts"), own).unwrap();
    let now = model.rebuild().unwrap();
    let file = written("posts", &now, 2, 2);
    for (name, value) in [("wide", 14.), ("tall", 40.)] {
        assert_follows("posts", &model, &file, (name, value, mm), FACETS);
    }
}

/// A round peg at a place
fn peg(name: &str, place: Option<PlannedTransform>) -> PlannedPart {
    let sketch = circle([mm(0.), mm(0.)], [0., 0.], mm(5.));
    part(name, pad("shaft", sketch, mm(12.)), vec![], place)
}

#[test]
fn one_part_can_have_a_place_that_follows_a_size() {
    let place = shift(of("far"), mm(0.), mm(0.));
    let model = model("alone", &[("far", mm(-20.))], vec![peg("peg", Some(place))]);
    let file = written("alone", &model.rebuild().unwrap(), 1, 1);
    for far in [35., 0.] {
        assert_follows("alone", &model, &file, ("far", far, mm), FACETS);
    }
}

#[test]
fn parts_without_sizes_stand_still() {
    let place = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosX, degrees(90.)),
        shift(mm(3.), mm(-4.), mm(5.)),
    ]);
    let parts = vec![peg("low", None), peg("high", Some(place))];
    let now = model("still", &[], parts).rebuild().unwrap();
    written("still", &now, 1, 0);
}

/// Whole-model export must preserve the item and reason for the CLI.
fn axis_refusal(now: &Rebuilt, item: &str, property: &str) -> String {
    use feruscad_exchange::{
        ExportScope, ParametricExportError, ParametricTarget, export_parametric_scope,
    };

    let error = export_parametric_scope(
        now,
        &ExportScope::WholeModel,
        ParametricTarget::Fusion,
        HistoryMode::Strict,
    )
    .unwrap_err();
    let ParametricExportError::StrictHistoryRefused {
        target: ParametricTarget::Fusion,
        part,
        reasons,
    } = error
    else {
        panic!("{error:?}");
    };
    assert_eq!(&part, now.model().name());
    let [reason] = reasons.as_slice() else {
        panic!("{reasons:?}");
    };
    assert_eq!(reason.item, item);
    assert_eq!(reason.property, property);
    assert_eq!(reason.outcome, Outcome::Unsupported);
    assert_eq!(reason.reason, "joint_axis_not_recomputable");
    reason.consequence.clone().unwrap()
}

/// Fusion 2707.1.38 opened the old six-size joint at the right place, then lost
/// the tilt on Compute All. Only an explicitly fixed placement can keep this pose.
#[test]
fn a_part_without_a_common_axis_cannot_claim_a_driven_joint() {
    use feruscad_exchange::{FixedReason, OccurrenceRelationship};

    let x = CardinalAxis::PosX;
    let y = CardinalAxis::PosY;
    let z = CardinalAxis::PosZ;
    for (label, mut turns, tilt) in [
        (
            "leaning",
            vec![turn(x, degrees(35.)), turn(y, degrees(-20.))],
            None,
        ),
        (
            "compound",
            vec![
                turn(z, degrees(40.)),
                turn(y, degrees(35.)),
                turn(x, degrees(20.)),
            ],
            None,
        ),
        (
            "driven_tilt",
            vec![turn(x, of("tilt")), turn(y, degrees(-20.))],
            Some(35.),
        ),
    ] {
        turns.push(shift(mm(4.), of("gap") / 2., of("gap")));
        let place = PlannedTransform::Compose(turns);
        let parts = vec![peg("low", None), peg("high", Some(place))];
        let mut sizes = vec![("gap", mm(17.))];
        if let Some(angle) = tilt {
            sizes.push(("tilt", degrees(angle)));
        }
        let model = model(label, &sizes, parts);
        let now = model.rebuild().unwrap();
        let why = axis_refusal(&now, "high", "placement");
        assert!(why.contains("axis-aligned frame"), "{why}");

        let file = write_fusion_assembly(&now, HistoryMode::AllowFixed).unwrap();
        assert_eq!(file.export.editability, CheckedIntermediateSolid);
        let Some(OccurrenceRelationship::FixedPlacement {
            reason: FixedReason::FormulasNotWritten { because },
        }) = file.relationships.of("high")
        else {
            panic!("{:?}", file.relationships);
        };
        assert_eq!(because, &why);
        assert!(file.export.transfers.iter().any(|own| {
            own.item == "high"
                && own.outcome == Outcome::Unsupported
                && own.reason == "joint_axis_not_recomputable"
        }));
        let sample = format!("{label}_fixed");
        save(&sample, &file, &now);
        let places: Vec<_> = now.placed().iter().map(|own| own.place).collect();
        let unchanged = |edit: Edit| {
            let (name, value, _) = edit;
            assert_same(&sample, &file.edited(name, value).unwrap(), &now, FACETS);
            expect(&sample, &file, Some(edit), &now, (&places, FACETS));
        };
        let (_, joints) = motions::stored(&file);
        assert_eq!(joints, 0);
        if tilt.is_some() {
            for angle in [0., -60.] {
                let edited = model.with_parameter(&key("tilt"), degrees(angle)).unwrap();
                axis_refusal(&edited.rebuild().unwrap(), "high", "placement");
                unchanged(("tilt", angle, degrees));
            }
        }
        for gap in [17., 30., 5.] {
            unchanged(("gap", gap, mm));
        }
    }
}

/// A compound turn can still map one component axis to another. The fixed
/// quarter turn maps X to -Z, so the Z turn stays editable even at zero.
#[test]
fn a_quarter_turn_and_an_editable_turn_use_component_axes() {
    let place = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosY, degrees(90.)),
        turn(CardinalAxis::PosZ, of("tilt")),
        shift(mm(4.), of("gap") / 2., of("gap")),
    ]);
    let parts = vec![peg("low", None), peg("high", Some(place))];
    let sizes = [("gap", mm(17.)), ("tilt", degrees(35.))];
    let model = model("quarter_turn", &sizes, parts);
    let file = written("quarter_turn", &model.rebuild().unwrap(), 1, 1);
    for tilt in [0., -70., 120.] {
        assert_follows(
            "quarter_turn",
            &model,
            &file,
            ("tilt", tilt, degrees),
            FACETS,
        );
    }
    assert_follows("quarter_turn", &model, &file, ("gap", 5., mm), FACETS);
}

/// The axis of this part goes against the one that it turns around
#[test]
fn a_part_upside_down_follows_its_turn() {
    let place = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosX, degrees(180.)),
        shift(mm(20.), mm(0.), of("gap")),
        turn(CardinalAxis::PosZ, of("swing")),
    ]);
    let parts = vec![peg("low", None), peg("high", Some(place))];
    let sizes = [("gap", mm(17.)), ("swing", degrees(20.))];
    let model = model("upside_down", &sizes, parts);
    let file = written("upside_down", &model.rebuild().unwrap(), 1, 1);
    for swing in [75., -130.] {
        assert_follows(
            "upside_down",
            &model,
            &file,
            ("swing", swing, degrees),
            FACETS,
        );
    }
    assert_follows("upside_down", &model, &file, ("gap", 5., mm), FACETS);
}

#[test]
fn a_place_that_turns_around_two_directions_is_refused() {
    let place = PlannedTransform::Compose(vec![
        turn(CardinalAxis::PosX, of("tilt")),
        turn(CardinalAxis::PosZ, of("tilt")),
    ]);
    let parts = vec![peg("low", None), peg("high", Some(place))];
    let now = model("gimbal", &[("tilt", degrees(20.))], parts)
        .rebuild()
        .unwrap();
    let Err(FusionExportError::AssemblyRefused(parts)) =
        write_fusion_assembly(&now, HistoryMode::Strict)
    else {
        panic!("a joint cannot do this");
    };
    let [own] = parts.as_slice() else {
        panic!("{parts:?}");
    };
    assert_eq!(own.part, key("high"));
    let reasons = &own.reasons;
    assert!(
        reasons.iter().any(|own| own.reason == "fixed_placement"),
        "{reasons:?}"
    );
}

/// A slab of another program, whose steps nobody knows
fn hardware() -> PlannedPart {
    let slab = feruscad_kernel::block(
        v3(8., 6., 4.),
        feruscad_kernel::BoxPosition::Corner(v3(0., 0., 0.)),
    )
    .unwrap();
    let first = FirstFeature {
        name: key("bought"),
        work: FirstWork::Imported(slab.into()),
    };
    let place = shift(of("width") + mm(5.), mm(0.), mm(0.));
    part("hardware", first, vec![], Some(place))
}

/// The model with one more part
fn with_part(model: &ParametricModel, more: PlannedPart) -> ParametricModel {
    let mut parts = model.parts().to_vec();
    parts.push(more);
    let own = ModelParts {
        parameters: model.parameters().clone(),
        parts,
        ..Default::default()
    };
    ParametricModel::new(model.name().clone(), own).unwrap()
}

#[test]
fn a_part_without_steps_is_refused_or_kept_as_it_is() {
    let model = with_part(&plate_and_pin(), hardware());
    let now = model.rebuild().unwrap();
    match write_fusion_assembly(&now, HistoryMode::Strict) {
        Err(FusionExportError::AssemblyRefused(parts)) => {
            let [own] = parts.as_slice() else {
                panic!("{parts:?}");
            };
            assert_eq!(own.part, key("hardware"));
            let reasons = &own.reasons;
            assert!(!reasons.is_empty());
            assert!(
                reasons
                    .iter()
                    .all(|own| own.outcome == Outcome::Unsupported && !own.reason.is_empty()),
                "{reasons:?}"
            );
            assert!(
                reasons.iter().any(|own| own.item == "bought"),
                "{reasons:?}"
            );
        }
        other => panic!("{other:?}"),
    }

    let file = write_fusion_assembly(&now, HistoryMode::AllowFixed).unwrap();
    save("hardware", &file, &now);
    assert_eq!(file.export.editability, CheckedIntermediateSolid);
    assert_eq!(file.components().count(), 3);
    let transfers = &file.export.transfers;
    assert!(
        transfers
            .iter()
            .any(|own| own.item == "hardware/bought" && own.outcome == Outcome::Unsupported),
        "{transfers:?}"
    );
    // the body stays as it is, and its place still follows the plate
    assert_follows("hardware", &model, &file, ("width", 84., mm), FACETS);
}

#[test]
fn equal_parts_that_a_mate_stacks_share_a_component() {
    let [low, high] = ["low", "high"].map(|name| {
        let sketch = rectangle(of("side"), of("side"), [20., 20.]);
        part(name, pad("slab", sketch, of("thickness")), vec![], None)
    });
    let face = |of: &str, face: FaceName| OccurrenceFace { of: key(of), face };
    let [ground, stacked] = [("low", true), ("high", false)].map(|(name, is_held)| Occurrence {
        name: key(name),
        part: key(name),
        place: Placement::STILL,
        is_held,
    });
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("side"), mm(20.)), (key("thickness"), mm(5.))])
            .unwrap(),
        parts: vec![low, high],
        occurrences: vec![ground, stacked],
        mates: vec![PlannedMate {
            name: key("stack"),
            stays: face("low", FaceName::feature("slab").end()),
            moves: face("high", FaceName::feature("slab").start()),
            rule: PlannedMateRule::Coincident,
        }],
        ..Default::default()
    };
    let model = ParametricModel::new(key("stack"), own).unwrap();
    let now = model.rebuild().unwrap();
    let file = written("stack", &now, 1, 1);
    assert_eq!(file.components().collect::<Vec<_>>(), ["low"]);
    assert_eq!(
        file.relationships.counts().to_string(),
        "1 functioning joints, 0 driven placements, 0 fixed placements, 1 grounded bases, 0 dropped mates"
    );
    assert_follows("stack", &model, &file, ("thickness", 7., mm), FACETS);
}

/// The archive with other bytes in the records of its design
fn with_design(bytes: &[u8], change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for index in 0..archive.len() {
        let mut member = archive.by_index(index).unwrap();
        let name = member.name().unwrap().into_owned();
        if name.ends_with('/') {
            out.add_directory(name, plain).unwrap();
            continue;
        }
        let mut own = Vec::new();
        member.read_to_end(&mut own).unwrap();
        if name.contains("FusionDesignSegmentType1") && name.ends_with("BulkStream.dat") {
            change(&mut own);
        }
        out.start_file(name, plain).unwrap();
        out.write_all(&own).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// Puts other bytes in all places that have the old ones, and says how many there are
fn swap(own: &mut [u8], old: &[u8], new: &[u8]) -> usize {
    assert_eq!(old.len(), new.len());
    let places: Vec<_> = (0..=own.len() - old.len())
        .filter(|&at| own[at..].starts_with(old))
        .collect();
    for &at in &places {
        own[at..at + old.len()].copy_from_slice(new);
    }
    places.len()
}

#[test]
fn a_damaged_archive_is_refused() {
    let now = plate_and_pin().rebuild().unwrap();
    let file = write_fusion_assembly(&now, HistoryMode::Strict).unwrap();
    let bytes = &file.export.bytes;
    file.check(&with_design(bytes, |_| {})).unwrap();

    // the last column of the pin's place is 3, 1.5 and 1.7 cm, and the 1.7 comes with a row end
    let place = |z: f64| {
        let row = [0., 0., 1., z, 0., 0., 0., 1.];
        row.into_iter()
            .flat_map(f64::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let words =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    for (label, old, new) in [
        ("place", place(1.7), place(1.8)),
        (
            "value",
            1.7_f64.to_le_bytes().to_vec(),
            1.8_f64.to_le_bytes().to_vec(),
        ),
        ("equation", words("width / 10"), words("width / 12")),
        ("name", words("width"), words("depth")),
    ] {
        let damaged = with_design(bytes, |own| {
            assert!(swap(own, &old, &new) > 0, "{label}");
        });
        let refused = file.check(&damaged);
        assert!(
            matches!(
                refused,
                Err(FusionExportError::Internal(FusionFault::Readback(_)))
            ),
            "{label}: {refused:?}"
        );
    }
    let refused = file.check(&bytes[..bytes.len() / 2]);
    assert!(matches!(
        refused,
        Err(FusionExportError::Internal(FusionFault::Readback(_)))
    ));
    assert!(file.edited("nobody", 1.).is_err());
}
