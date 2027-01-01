//! Models that people author through the SDK and the language, sent through CADIR and back

use feruscad::{
    Key, Length, Name, Outcome as IntentOutcome, ParametricModel, Point3, Rebuilt, Solid, mm,
};
use feruscad_exchange::{
    Outcome, Transfer,
    cadir::{
        CadirTranslationMode::{AllowLossy, Strict},
        export_parametric_to_cadir, import_parametric_from_cadir_json, partition_losses,
    },
};
use feruscad_files::parametric::{Formula, PlannedMate, PlannedMateRule};
use feruscad_lang::{parametric::lower, source::Source};

/// Facets of round shapes land elsewhere for each of these
const SIZES: [f64; 7] = [0.35, 1., 7.3, 12.7, 100. / 3., 101.6, 250.];

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn from_language(body: &str) -> ParametricModel {
    let source = Source::new("model.fcad", format!("//! A model for CADIR\n{body}"));
    let model = lower(&source, key("model"))
        .unwrap_or_else(|e| panic!("{e:?}\n{body}"))
        .into_complete()
        .unwrap_or_else(|e| panic!("{:?}\n{body}", e.omissions()));
    assert!(
        model
            .transfers()
            .iter()
            .all(|t| t.outcome == IntentOutcome::Translated)
    );
    model
}

fn is_editable(transfers: &[Transfer]) -> bool {
    (transfers.iter()).any(|t| t.property == "feature" && t.reason == "editable_primitive")
}

#[track_caller]
fn assert_same(label: &str, source: &Rebuilt, read: &Rebuilt) {
    let [a, b] = [source, read].map(|built| built.model());
    for (name, _) in a.parameters().formulas() {
        let [a, b] = [a, b].map(|model| model.parameters().value(name).unwrap());
        assert_eq!(a, b, "{label}: {name}");
    }
    assert_eq!(source.parts().len(), read.parts().len(), "{label}");
    for part in a.parts() {
        let own = &source
            .part(&part.name)
            .unwrap()
            .single_body()
            .unwrap()
            .solid;
        let other = read.part(&part.name).unwrap();
        assert!(other.matches_solid(own), "{label}: {}", part.name);
    }
    for occurrence in b.occurrences() {
        let [a, b] = [source, read].map(|built| built.place(&occurrence.name).unwrap().numbers());
        let is_same = a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-9);
        assert!(is_same, "{label}: {} {a:?} {b:?}", occurrence.name);
    }
    let mates = [a, b].map(|model| {
        let meaning = |mate: &PlannedMate| {
            let value = match &mate.rule {
                PlannedMateRule::Distance(own) | PlannedMateRule::Angle(own) => {
                    Some(model.parameters().value_of(own).unwrap())
                }
                _ => None,
            };
            let rule = std::mem::discriminant(&mate.rule);
            let (stays, moves) = (mate.stays.clone(), mate.moves.clone());
            (mate.name.clone(), stays, moves, rule, value)
        };
        model.mates().iter().map(meaning).collect::<Vec<_>>()
    });
    assert_eq!(mates[0], mates[1], "{label}");
}

/// The model that strict translations both ways give, which has the same parts, places and values
#[track_caller]
fn strictly(label: &str, model: &ParametricModel) -> ParametricModel {
    let source = model.rebuild().unwrap();
    let sent = export_parametric_to_cadir(model, &source, Strict)
        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
    assert!(is_editable(&sent.transfers), "{label}");
    let read = import_parametric_from_cadir_json(&sent.json, Strict)
        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
    assert!(is_editable(&read.transfers), "{label}");
    assert_same(label, &source, &read.model.rebuild().unwrap());
    read.model
}

/// Both models follow each parameter in the same way
#[track_caller]
fn follows_edits(label: &str, model: &ParametricModel, read: &ParametricModel) {
    for (name, _) in model.parameters().formulas() {
        let value = model.parameters().value(name).unwrap().value * 1.125;
        let [a, b] = [model, read].map(|model| {
            let edited = model.clone().with_parameter(name, Formula::mm(value));
            edited.unwrap().rebuild().unwrap()
        });
        assert_same(&format!("{label}, {name}"), &a, &b);
    }
}

/// A shape and how its source reads with two sizes
type Written = (&'static str, fn(&str, &str) -> String);

type Primitive = (&'static str, fn(Length, Point3) -> feruscad::Result<Solid>);

const ROUND: [Primitive; 4] = [
    ("cylinder", |s, at| Solid::cylinder(s, s * 1.7, at)),
    ("cone", |s, at| Solid::cone(s, s * 0.4, s * 1.3, at)),
    ("sphere", Solid::sphere),
    ("torus", |s, at| Solid::torus(s, s * 0.3, at)),
];

#[test]
fn sdk_primitives_stay_editable() {
    for (shape, make) in ROUND {
        for size in SIZES {
            let raised = Point3::new(mm(3.5), mm(-20.25), mm(0.1));
            let places = [Point3::ORIGIN, raised];
            for at in &places[..if size == SIZES[3] { 2 } else { 1 }] {
                let at = *at;
                let label = format!("{shape} {size} at {at}");
                let solid = make(mm(size), at).unwrap();
                let model = solid.to_parametric(&Name::new("sample").unwrap()).unwrap();
                let model = model.into_complete().unwrap();
                assert!(!model.parameters().formulas().is_empty(), "{label}");
                let read = strictly(&label, &model);
                if size == SIZES[3] {
                    follows_edits(&label, &model, &read);
                }
            }
        }
    }
}

// a CADIR box starts at a corner, and half of a parameter has no form there
#[test]
fn an_sdk_block_keeps_its_solid_and_reports_its_fixed_history() {
    let solid = Solid::block(mm(30.), mm(20.), mm(7.3), Point3::ORIGIN).unwrap();
    let model = solid.to_parametric(&Name::new("sample").unwrap()).unwrap();
    let model = model.into_complete().unwrap();
    let source = model.rebuild().unwrap();
    assert!(export_parametric_to_cadir(&model, &source, Strict).is_err());
    let sent = export_parametric_to_cadir(&model, &source, AllowLossy).unwrap();
    assert!(!is_editable(&sent.transfers));
    assert!(
        (partition_losses(&sent.transfers).iter())
            .any(|t| t.item == "sample/sample" && t.reason == "editable_history_fixed")
    );
    let read = import_parametric_from_cadir_json(&sent.json, Strict).unwrap();
    assert_same("block", &source, &read.model.rebuild().unwrap());
}

#[test]
fn language_primitives_stay_editable() {
    // each as it is written with numbers, and with sizes from the constants `a` and `b`
    let shapes: [Written; 7] = [
        ("cylinder", |a, b| {
            format!("cylinder(radius: {a}, height: {b}, at: (0mm, 0mm, 0mm))?")
        }),
        ("raised cylinder", |a, b| {
            format!("cylinder(radius: {a}, height: {b}, at: (1.5mm, -2mm, 4.1mm))?")
        }),
        ("cone", |a, b| {
            format!("cone(bottom: {a}, top: 0mm, height: {b}, at: (0mm, 0mm, 0mm))?")
        }),
        ("sphere", |a, _| {
            format!("sphere(radius: {a}, center: (0mm, 0mm, 0mm))?")
        }),
        ("torus", |a, b| {
            format!("torus(ring: {a} + {b}, tube: {b}, center: (0mm, 0mm, 0mm))?")
        }),
        ("circle", |a, b| {
            format!("circle(radius: {a})?.extrude({b})?")
        }),
        ("offset circle", |a, b| {
            format!("circle(radius: {a}, at: (12mm, 0.1mm))?.extrude({b})?")
        }),
    ];
    for (shape, write) in shapes {
        for size in SIZES {
            let (a, b) = (format!("{size}mm"), format!("{}mm", size * 0.4));
            let numbers = write(&a, &b);
            let label = format!("{shape} {size}");
            let part = |solid: &str| {
                format!(
                    "fn build() -> Result<Design> {{\n    design(parts: [part(\"sample\", {solid})?])\n}}"
                )
            };
            strictly(&label, &from_language(&part(&numbers)));
            if shape == "torus" {
                continue;
            }
            let constants = format!("let a = {a}\nlet b = {b}\n{}", part(&write("a", "b")));
            let model = from_language(&constants);
            let label = format!("{label} from constants");
            let read = strictly(&label, &model);
            if size == SIZES[3] {
                follows_edits(&label, &model, &read);
            }
        }
    }
}

#[test]
fn a_language_box_with_fixed_sizes_stays_editable() {
    for size in SIZES {
        for center in ["(0mm, 0mm, 0mm)", "(3.3mm, -7mm, 0.1mm)"] {
            let depth = size * 0.7;
            let source = format!(
                "fn build() -> Result<Design> {{\n    design(parts: [part(\"sample\", \
                 box(width: {size}mm, depth: {depth}mm, height: 2.3mm, center: {center})?)?])\n}}"
            );
            strictly(&format!("box {size} at {center}"), &from_language(&source));
        }
    }
}

const STACK: &str = r#"fn build() -> Result<Design> {
    let low = cylinder(radius: 20mm, height: 6mm, at: (0mm, 0mm, 0mm))?.named("low")?
    let middle = cylinder(radius: 14.7mm, height: 5mm, at: (0mm, 0mm, 0mm))?.named("middle")?
    let high = cylinder(radius: 9mm, height: 3.1mm, at: (0mm, 0mm, 0mm))?.named("high")?
    let rail = part("rail", low)?
    let slide = part("slide", middle, place: (5mm, 0mm, 20mm))?
    let cap = part("cap", high, place: (0mm, 7mm, 40mm))?
    let first = low.named_face("low".end())?.seat(of: rail)?
        .distance(middle.named_face("middle".start())?.seat(of: slide)?, gap: 0.4mm)?
    let second = middle.named_face("middle".end())?.seat(of: slide)?
        .distance(high.named_face("high".start())?.seat(of: cap)?, gap: -0.7mm)?
    let third = middle.named_face("middle".side(0, of: 1))?.seat(of: slide)?
        .concentric(high.named_face("high".side(0, of: 1))?.seat(of: cap)?)?
    let mated = assembly("all", parts: [rail, slide, cap])?.mated([MATES], held: [rail])?
    design(parts: mated.parts()?)
}"#;

#[test]
fn a_mated_assembly_comes_back_in_every_order() {
    for order in [
        "first, second, third",
        "first, third, second",
        "second, first, third",
        "second, third, first",
        "third, first, second",
        "third, second, first",
    ] {
        let model = from_language(&STACK.replace("MATES", order));
        assert_eq!(model.mates().len(), 3, "{order}");
        let source = model.rebuild().unwrap();
        let sent = export_parametric_to_cadir(&model, &source, Strict)
            .unwrap_or_else(|e| panic!("{order}: {e:?}"));
        let read = import_parametric_from_cadir_json(&sent.json, Strict)
            .unwrap_or_else(|e| panic!("{order}: {e:?}"));
        assert!(
            read.transfers
                .iter()
                .all(|t| t.outcome != Outcome::Unsupported)
        );
        // the document has the places that the mates give, and the model the ones before them
        let parts = [&model, &read.model].map(|model| {
            let own = model.occurrences().iter();
            own.map(|own| (own.name.clone(), own.part.clone(), own.is_held))
                .collect::<Vec<_>>()
        });
        assert_eq!(parts[0], parts[1], "{order}");
        assert_same(order, &source, &read.model.rebuild().unwrap());
    }
}
