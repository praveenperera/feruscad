//! Exact Inventor parts with optional editable history

mod assembly;
mod audit;
mod browser;
mod bytes;
mod class;
mod design;
mod display;
mod document;
mod graph;
mod history;
mod kernel;
mod lineage;
mod links;
mod lower;
mod names;
mod origin;
mod package;
mod parameters;
mod part;
mod properties;
pub(super) mod read;
mod readback;
mod records;
mod results;
mod rse;
mod sab;

/// Export and read back an IPT with equations, XY sketches, pads, pockets,
/// through holes and selected upright rounds and chamfers. Strict mode
/// refuses steps that need a fixed base. AllowFixed freezes the steps
/// below top-face bosses, blind cuts and through cuts over other editable
/// pads or taller fixed bases. Full-round ends and ambiguous multi-loop
/// first sketches can fall back to a fixed solid. 0 native Autodesk
/// Inventor runs
pub use history::{InventorEditability, InventorExport, InventorExportError, export_inventor};

pub use assembly::{export_inventor_assembly, read_inventor_assembly};

use crate::{ExactBody, Origin, Outcome, Transfer};
use eyre::{Result, ensure};
use feruscad_kernel::{EdgeCurve, Placement, Surface, TrimmedSurface};
use sha2::{Digest, Sha256};

const NATIVE_STATUS: &str = "0 native Autodesk Inventor runs — unverified in Inventor";
const EDITABILITY: &str = "Fixed imported B-Rep solid. No editable feature timeline.";

pub(super) fn notices(geometry: Outcome) -> [Transfer; 2] {
    [
        Transfer::imported("document", "geometry", geometry, "fixed_imported_brep")
            .detail(EDITABILITY),
        Transfer {
            origin: Origin::Generated,
            ..Transfer::imported(
                "document",
                "validation",
                Outcome::Unsupported,
                "no_native_validation",
            )
            .detail(NATIVE_STATUS)
        },
    ]
}

pub(super) fn supported(body: &ExactBody) -> Result<()> {
    let trim = body.boundary();
    for (i, face) in trim.faces.iter().enumerate() {
        ensure!(
            !face.outlines.is_empty()
                || body.point_loops().contains_key(&i)
                || matches!(face.surface, TrimmedSurface::Plain(Surface::Sphere { .. })),
            "untrimmed IPT face"
        );
        if let TrimmedSurface::Plain(Surface::Torus {
            ring_radius,
            tube_radius,
            ..
        }) = face.surface
        {
            ensure!(
                ring_radius > tube_radius && tube_radius > 0.,
                "self-intersecting torus"
            );
        }
    }
    ensure!(
        trim.faces.iter().all(|face| matches!(
            face.surface,
            TrimmedSurface::Spline { .. }
                | TrimmedSurface::Plain(
                    Surface::Flat { .. }
                        | Surface::Cylinder { .. }
                        | Surface::Cone { .. }
                        | Surface::Sphere { .. }
                        | Surface::Torus { .. }
                )
        )),
        "unsupported IPT surface. No faceting"
    );
    ensure!(
        trim.edges.iter().all(|edge| matches!(
            edge.curve,
            EdgeCurve::Line | EdgeCurve::Ellipse { .. } | EdgeCurve::Spline(_)
        )),
        "unsupported IPT curve. No faceting"
    );
    Ok(())
}

pub(super) fn write_body(body: &ExactBody, world: Placement, occurrence: &str) -> Result<Vec<u8>> {
    let kernel = kernel::encode(body, world)?;
    let key = format!("fixed-{:x}-{occurrence}", Sha256::digest(&kernel.stream));
    part::write(kernel, &key, EDITABILITY)
}

pub(super) fn write_model_body(
    body: &ExactBody,
    world: Placement,
    model: &str,
    part_name: &str,
) -> Result<Vec<u8>> {
    let kernel = kernel::encode(body, world)?;
    part::fixed(kernel, model, part_name, EDITABILITY)
}

pub(super) fn verify(bytes: &[u8], body: &ExactBody, world: Placement) -> Result<()> {
    let saved = readback::solid(bytes)?;
    verify_body(body, &saved, world)
}

fn verify_body(body: &ExactBody, saved: &ExactBody, world: Placement) -> Result<()> {
    let placed = body.solid.moved(world.map())?;
    ensure!(body.same_trims(saved, world)?, "IPT edge or vertex changed");
    ensure!(
        crate::exact::matches(&placed.topology()?, &saved.solid.topology()?)?,
        "IPT face or surface changed"
    );
    crate::exact::check_volume(&placed, &saved.solid, 0.022)?;
    let source = body.boundary();
    let result = saved.boundary();
    ensure!(
        source.faces.len() == result.faces.len()
            && source
                .faces
                .iter()
                .zip(result.faces.iter())
                .all(|(a, b)| a.outlines == b.outlines),
        "IPT face loops changed"
    );
    ensure!(
        body.point_loops().len() == saved.point_loops().len()
            && body.point_loops().iter().all(|(face, &tip)| saved
                .point_loops()
                .get(face)
                .is_some_and(|&p| world.point(tip).distance_to(p) < 1e-6)),
        "IPT cone tip changed"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::readback;
    use crate::{Exchange, Inputs, Limits, Policy, Refusal, Selection, Target};
    use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
    use feruscad_kernel::{BoxPosition, ORIGIN, Placement, block, v3};
    use std::f64::consts::PI;

    #[test]
    fn step_copy_reopens_in_assembly_coordinates() {
        let shape = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
            .unwrap()
            .painted();
        let group = StepGroup {
            name: "pair".parse().unwrap(),
            children: vec![StepChild::Part(StepPart {
                name: "box".parse().unwrap(),
                shape: &shape,
                places: vec![
                    Placement::default(),
                    Placement::shift(v3(13., -7., 4.)).unwrap(),
                ],
            })],
        };
        let step = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
            .unwrap()
            .into_text();
        let session =
            Exchange::open(Inputs::new("pair.step", step.as_bytes()), Limits::default()).unwrap();
        let plan = |selection| {
            session.plan(
                session.select(selection).unwrap(),
                Target::Ipt,
                Policy::default(),
            )
        };
        assert!(matches!(
            plan(Selection::Whole),
            Err(Refusal::OneSolidRequired { .. })
        ));
        let selected = Selection::Subset(vec![session.inspect().items[0].occurrences[1].clone()]);
        let mut bytes = vec![];
        plan(selected).unwrap().execute(&mut bytes, |_| {}).unwrap();
        let part = readback::solid(&bytes).unwrap();
        let bounds = part.solid.bounds();
        assert!(bounds.low.distance_to(v3(13., -7., 4.)) < 1e-8);
        assert!(bounds.high.distance_to(v3(14., -5., 7.)) < 1e-8);
        assert!((part.solid.volume() - 6.).abs() < 1e-8);
    }

    pub(super) fn round_trip(shape: feruscad_kernel::Solid) -> crate::ExactBody {
        let shape = shape.painted();
        let group = StepGroup {
            name: "round".parse().unwrap(),
            children: vec![StepChild::Part(StepPart {
                name: "round".parse().unwrap(),
                shape: &shape,
                places: vec![Placement::default()],
            })],
        };
        let file = write_step(&group, RoundFaces::Exact, StepSchema::Ap242).unwrap();
        assert_eq!(file.curved.facets, 0);
        let session = Exchange::open(
            Inputs::new("round.step", file.text().as_bytes()),
            Limits::default(),
        )
        .unwrap();
        let selected = session.select(Selection::Whole).unwrap();
        let mut bytes = Vec::new();
        session
            .plan(selected, Target::Ipt, Policy::default())
            .unwrap()
            .execute(&mut bytes, |_| {})
            .unwrap();
        readback::solid(&bytes).unwrap()
    }

    #[test]
    fn through_hole_keeps_its_hollow_cylinder_and_circular_rims() {
        use feruscad_kernel::{EdgeCurve, RoundOptions, Surface, TrimmedSurface, cylinder};
        let plate = block(v3(10., 10., 2.), BoxPosition::Corner(ORIGIN)).unwrap();
        let tool = cylinder(
            2.,
            4.,
            RoundOptions {
                at: v3(5., 5., -1.),
                ..Default::default()
            },
        )
        .unwrap();
        let saved = round_trip(plate.cut(&tool).unwrap());
        assert!(saved.boundary().faces.iter().any(|f| matches!(
            f.surface,
            TrimmedSurface::Plain(Surface::Cylinder { hollow: true, .. })
        )));
        assert!(
            saved
                .boundary()
                .edges
                .iter()
                .filter(|e| matches!(e.curve, EdgeCurve::Ellipse { .. }))
                .count()
                >= 2
        );
        assert!((saved.solid.volume() - (200. - 8. * PI)).abs() < 0.01);
    }

    #[test]
    fn trimmed_torus_keeps_its_analytic_surface() {
        use feruscad_kernel::{Surface, TrimmedSurface, torus};
        let ring = torus(4., 1., Default::default()).unwrap();
        let half = block(v3(12., 6., 4.), BoxPosition::Corner(v3(-6., -6., -2.))).unwrap();
        let saved = round_trip(ring.cut(&half).unwrap());
        assert!(
            saved
                .boundary()
                .faces
                .iter()
                .any(|f| matches!(f.surface, TrimmedSurface::Plain(Surface::Torus { .. })))
        );
        assert!((saved.solid.volume() - 4. * PI * PI).abs() < 0.05);
    }

    #[test]
    fn step_cone_keeps_its_apex_in_the_saved_part() {
        let shape = feruscad_kernel::cone(3., 0., 4., Default::default())
            .unwrap()
            .painted();
        let group = StepGroup {
            name: "cone".parse().unwrap(),
            children: vec![StepChild::Part(StepPart {
                name: "cone".parse().unwrap(),
                shape: &shape,
                places: vec![Placement::default()],
            })],
        };
        let text = write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
            .unwrap()
            .into_text();
        let session =
            Exchange::open(Inputs::new("cone.step", text.as_bytes()), Limits::default()).unwrap();
        let selected = session.select(Selection::Whole).unwrap();
        let mut bytes = Vec::new();
        session
            .plan(selected, Target::Ipt, Policy::default())
            .unwrap()
            .execute(&mut bytes, |_| {})
            .unwrap();
        let saved = readback::solid(&bytes).unwrap();
        assert_eq!(saved.point_loops().len(), 1);
        assert!(
            saved
                .point_loops()
                .values()
                .next()
                .unwrap()
                .distance_to(v3(0., 0., 4.))
                < 1e-7
        );
    }
}
