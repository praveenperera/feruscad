//! The same solids as AP214 and as AP242

use feruscad_files::ImportErrorKind::{BadUnit, Missing, Truncated};
use feruscad_files::{
    PartName, RoundFaces, StepChild, StepFile, StepForm, StepGroup, StepModel, StepPart,
    StepSchema, StepWriteError, write_step,
};
use feruscad_kernel::{Affine, Color, FaceNumber, Id, Painted, Placement, Solid, Surface, v3};

use super::step_read::damage_of;
use super::step_sample::{changed, read};
use super::step_write::hollowed;
use super::support::{assert_near, plate, rod, stood};

const AP242: &str = "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }";
const RED: Color = Color {
    red: 200,
    green: 30,
    blue: 30,
};
const STEEL: Color = Color {
    red: 160,
    green: 165,
    blue: 170,
};

fn named(name: &str) -> PartName {
    name.parse().unwrap()
}

fn part<'a>(name: &str, shape: &'a Painted, places: &[Placement]) -> StepChild<'a> {
    StepChild::Part(StepPart {
        name: named(name),
        shape,
        places: places.to_vec(),
    })
}

fn shifted(x: f64, y: f64, z: f64) -> Placement {
    Placement::shift(v3(x, y, z)).unwrap()
}

/// A bored plate, a hollow box in a group, and a pin at three places
struct Machine {
    plate: Painted,
    hollow: Painted,
    pin: Painted,
}

impl Machine {
    fn new() -> Self {
        let bored = plate(30.0, 20.0, 4.0)
            .cut(&rod(3.0, 8.0, v3(10.0, 10.0, -2.0)))
            .unwrap();
        let hollow = hollowed(
            &plate(10.0, 10.0, 10.0),
            &stood(6.0, 6.0, 6.0, v3(2.0, 2.0, 2.0)),
        );
        Self {
            plate: bored.painted().with_color(RED),
            hollow: hollow.painted(),
            pin: rod(2.9, 12.0, v3(0.0, 0.0, 0.0))
                .painted()
                .with_color(STEEL),
        }
    }

    fn write(&self, schema: StepSchema) -> StepFile {
        let turned = Placement::new(Affine {
            x: v3(0.0, 1.0, 0.0),
            y: v3(-1.0, 0.0, 0.0),
            z: v3(0.0, 0.0, 1.0),
            origin: v3(40.0, 0.0, 1.0),
        })
        .unwrap();
        let inner = StepGroup {
            name: named("box with pin"),
            children: vec![
                part("hollow", &self.hollow, &[Placement::STILL]),
                part("pin", &self.pin, &[shifted(5.0, 5.0, 10.0)]),
            ],
        };
        let machine = StepGroup {
            name: named("machine"),
            children: vec![
                part("plate", &self.plate, &[Placement::STILL]),
                part(
                    "pin",
                    &self.pin,
                    &[shifted(10.0, 10.0, -2.0), shifted(60.0, 0.0, 0.0)],
                ),
                StepChild::Group(inner, turned),
            ],
        };
        write_step(&machine, RoundFaces::Exact, schema).unwrap()
    }
}

/// The lines of the data without their own numbers
fn data(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix('#')?.split_once('='))
        .map(|(_, body)| body)
        .collect()
}

fn count(text: &str, start: &str) -> usize {
    data(text)
        .iter()
        .filter(|line| line.starts_with(start))
        .count()
}

/// The radii of the cylinders, inner ones below zero
fn radii(s: &Solid) -> Vec<f64> {
    let mut out: Vec<f64> = (0..s.face_count())
        .filter_map(|f| match s.surface(FaceNumber::new(f))? {
            Surface::Cylinder { radius, hollow, .. } => Some(if hollow { -radius } else { radius }),
            _ => None,
        })
        .collect();
    out.sort_by(f64::total_cmp);
    out.dedup();
    out
}

#[test]
fn a_part_differs_between_the_schemas_only_in_what_names_the_schema() {
    let machine = Machine::new();
    let single = |schema| {
        let group = StepGroup {
            name: named("plate"),
            children: vec![part("plate", &machine.plate, &[Placement::STILL])],
        };
        write_step(&group, RoundFaces::Exact, schema).unwrap()
    };
    let (old, new) = (single(StepSchema::Ap214), single(StepSchema::Ap242));
    assert_eq!(
        (old.schema, new.schema),
        (StepSchema::Ap214, StepSchema::Ap242)
    );
    assert_eq!(new.text().lines().count(), old.text().lines().count());
    let changes: Vec<_> = old
        .text()
        .lines()
        .zip(new.text().lines())
        .filter(|(a, b)| a != b)
        .collect();
    let header = format!("FILE_SCHEMA(('{AP242}'));");
    assert_eq!(
        changes,
        [
            (
                "FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));",
                &*header,
            ),
            (
                "#1=APPLICATION_CONTEXT('core data for automotive mechanical design processes');",
                "#1=APPLICATION_CONTEXT('managed model based 3d engineering');",
            ),
            (
                "#2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);",
                "#2=APPLICATION_PROTOCOL_DEFINITION('international standard','ap242_managed_model_based_3d_engineering',2014,#1);",
            ),
        ]
    );
}

#[test]
fn an_ap242_assembly_has_closed_solids_and_says_which_products_are_assemblies() {
    let machine = Machine::new();
    let (old, new) = (
        machine.write(StepSchema::Ap214),
        machine.write(StepSchema::Ap242),
    );
    for (kind, wanted) in [
        ("PRODUCT(", 5),
        ("PRODUCT_RELATED_PRODUCT_CATEGORY('part',", 5),
        ("NEXT_ASSEMBLY_USAGE_OCCURRENCE(", 6),
        ("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(", 6),
        ("ITEM_DEFINED_TRANSFORMATION(", 6),
        ("ADVANCED_BREP_SHAPE_REPRESENTATION(", 3),
        ("MANIFOLD_SOLID_BREP(", 2),
        ("BREP_WITH_VOIDS(", 1),
        ("CYLINDRICAL_SURFACE(", 2),
        ("STYLED_ITEM(", 2),
        ("UNCERTAINTY_MEASURE_WITH_UNIT(", 1),
        ("OPEN_SHELL(", 0),
    ] {
        assert_eq!(count(new.text(), kind), wanted, "{kind}");
        assert_eq!(count(old.text(), kind), wanted, "{kind} in AP214");
    }
    let assemblies = "PRODUCT_RELATED_PRODUCT_CATEGORY('assembly',";
    assert_eq!(count(new.text(), assemblies), 2);
    assert_eq!(count(old.text(), assemblies), 0);
}

/// What a file says of a body, with the numbers as they are
#[derive(Debug, PartialEq)]
struct Told {
    name: String,
    places: Vec<Placement>,
    color: Option<Color>,
    radii: Vec<f64>,
    volume: f64,
}

fn told(m: &StepModel) -> Vec<Told> {
    m.bodies
        .iter()
        .map(|b| {
            let shape = b.painted().unwrap();
            let solid = shape.solid();
            Told {
                name: b.name.clone(),
                places: b.places().collect(),
                color: shape.color(),
                radii: radii(solid),
                volume: solid.volume_props().volume,
            }
        })
        .collect()
}

#[test]
fn an_ap242_assembly_reads_back_with_names_places_colors_and_exact_sizes() {
    let machine = Machine::new();
    let new = read(machine.write(StepSchema::Ap242).text()).unwrap();
    assert_eq!(new.unit, Some(1.0));
    let bodies = told(&new);
    let facts: Vec<_> = bodies
        .iter()
        .map(|b| (&*b.name, b.places.len(), b.color, &*b.radii))
        .collect();
    assert_eq!(
        facts,
        [
            ("plate", 1, Some(RED), &[-3.0][..]),
            ("pin", 3, Some(STEEL), &[2.9]),
            ("hollow", 1, None, &[]),
        ]
    );
    // the hollow stays one, at the place of its group
    assert_near(bodies[2].volume, 1000.0 - 216.0, 1e-6);
    let placed = &new.body("hollow").unwrap().placed().unwrap()[0];
    assert_near(placed.bounds().low.x, 30.0, 1e-9);
    assert_near(placed.bounds().low.z, 1.0, 1e-9);

    let old = read(machine.write(StepSchema::Ap214).text()).unwrap();
    assert_eq!(bodies, told(&old));
}

#[test]
fn a_damaged_ap242_file_is_refused() {
    let text = Machine::new().write(StepSchema::Ap242).into_text();
    let why = |text: &str| read(text).unwrap_err().kind;
    assert_eq!(why(&text[..text.len() / 2]), Truncated);
    assert_eq!(why(&changed(&text, "ENDSEC;\nEND-ISO", "ISO")), Truncated);
    assert_eq!(why(&changed(&text, ".MILLI.", ".GIGA.")), BadUnit);

    // a shell that is gone is a fault of its body alone
    let shell = text
        .lines()
        .find(|line| line.contains("=CLOSED_SHELL("))
        .unwrap();
    let broken = read(&changed(&text, &format!("{shell}\n"), "")).unwrap();
    assert_eq!(damage_of(&broken, "plate"), Missing);
    assert!(broken.body("pin").unwrap().solid().is_ok());
}

#[test]
fn ap242_refuses_a_hollow_too_large_for_full_edges() {
    use feruscad_kernel::{RingOptions, Tolerance, sphere};

    let ball = sphere(
        20.0,
        RingOptions {
            tolerance: Tolerance::new(0.0005, 1.15).unwrap(),
            ..RingOptions::default()
        },
    )
    .unwrap();
    let inside = stood(6.0, 6.0, 6.0, v3(-3.0, -3.0, -3.0));
    let hollow = hollowed(&ball, &inside).painted();
    let group = StepGroup {
        name: named("shell"),
        children: vec![part("shell", &hollow, &[Placement::STILL])],
    };
    let old = write_step(&group, RoundFaces::Exact, StepSchema::Ap214).unwrap();
    assert_eq!(old.form, StepForm::Corners);
    assert!(old.text().contains("=BREP_WITH_VOIDS("));
    assert!(old.text().contains("=SHAPE_REPRESENTATION("));
    drop(old);
    let result = write_step(&group, RoundFaces::Exact, StepSchema::Ap242);
    assert_eq!(
        result.err(),
        Some(StepWriteError::TooLarge { limit: 45_000_000 })
    );
}
