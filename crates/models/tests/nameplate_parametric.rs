//! Editable lettering and inlaid bodies.

mod support;

use feruscad::{Printer, Status, mm};
use feruscad_models::{Lettering, Model, Nameplate};
use support::{captured, edit, key, read, rebuilds_as};

#[test]
fn relief_and_size_follow_each_style() {
    for lettering in [Lettering::Raised, Lettering::Engraved, Lettering::Inlaid] {
        let plate = Nameplate {
            lettering,
            ..read(&[])
        };
        let design = plate.parametric(&Printer::unmeasured()).unwrap();
        let omissions: &[&str] = match lettering {
            Lettering::Raised | Lettering::Engraved => &[],
            Lettering::Inlaid => &[
                "part plate, body base: the model has no filament for it",
                "part plate, body letters: the model has no filament for it",
            ],
        };
        let model = captured(design.to_parametric().unwrap(), omissions);
        let before = rebuilds_as(&model, &plate);
        rebuilds_as(
            &edit(&before, "relief", 1.2),
            &Nameplate {
                relief: mm(1.2),
                ..plate.clone()
            },
        );
        for size in [8., 18., 20., 28., 40.] {
            let rebuilt = edit(&before, "size", size).rebuild().unwrap();
            let fresh = Nameplate {
                size: mm(size),
                ..plate.clone()
            }
            .build(&Printer::unmeasured())
            .unwrap();
            let part = rebuilt.part(&key("plate")).unwrap();
            assert_eq!(part.body_count(), fresh.parts()[0].bodies().len());
            for (_, status) in rebuilt.model().requirements() {
                assert_eq!(status, &Status::Measured);
            }
            for (body, wanted) in part.bodies().zip(fresh.parts()[0].bodies()) {
                let own = &body.solid;
                let solid = wanted.solid();
                assert!(own.bounds().low.distance_to(solid.bounds().low().into()) < 1e-9);
                assert!(own.bounds().high.distance_to(solid.bounds().high().into()) < 1e-9);
                // Only the fresh font rendering can add facets to a larger curve.
                assert!((own.volume() / solid.volume().in_mm3() - 1.0).abs() < 0.0006);
                assert!(own.centroid().distance_to(solid.centroid().into()) < 0.007);
            }
        }
    }
}

#[test]
fn straight_letters_keep_their_shape_when_resized() {
    let plate = Nameplate {
        text: "HI".into(),
        ..read(&[])
    };
    let design = plate.parametric(&Printer::unmeasured()).unwrap();
    let model = captured(design.to_parametric().unwrap(), &[]);
    let resized = edit(&model, "size", 28.0);
    rebuilds_as(
        &edit(&resized, "relief", 1.6),
        &Nameplate {
            size: mm(28.0),
            relief: mm(1.6),
            ..plate
        },
    );
}
