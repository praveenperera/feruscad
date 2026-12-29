use feruscad::{
    Formula, IntentKind, Key, Outcome, ParametricCapture, ParametricModel, Printer, Status,
};
use feruscad_models::{Inputs, Model};

pub fn read<M: Model>(args: &[String]) -> M {
    let mut inputs = Inputs::parse(args).unwrap();
    let model = M::read(&mut inputs).unwrap();
    inputs.finish().unwrap();
    model
}

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}

pub fn edit(model: &ParametricModel, name: &str, value: f64) -> ParametricModel {
    model
        .with_parameter(&key(name), Formula::mm(value))
        .unwrap()
}

#[track_caller]
pub fn rebuilds_as(model: &ParametricModel, expected: &impl Model) -> ParametricModel {
    let rebuilt = model.rebuild().unwrap();
    let fresh = expected.build(&Printer::unmeasured()).unwrap();
    assert_eq!(rebuilt.parts().len(), fresh.parts().len());
    for part in fresh.parts() {
        let actual = rebuilt.part(&key(part.name().as_str())).unwrap();
        let bodies = part.bodies();
        assert_eq!(actual.body_count(), bodies.len());
        for (body, wanted) in actual.bodies().zip(bodies) {
            let own = &body.solid;
            let solid = wanted.solid();
            let volume = solid.volume().in_mm3();
            assert!(
                (own.volume() - volume).abs() < 1e-6,
                "{} vs {volume}",
                own.volume()
            );
            assert!(own.bounds().low.distance_to(solid.bounds().low().into()) < 1e-9);
            assert!(own.bounds().high.distance_to(solid.bounds().high().into()) < 1e-9);
            assert!(own.centroid().distance_to(solid.centroid().into()) < 1e-6);
        }
    }
    for (req, status) in rebuilt.model().requirements() {
        assert_eq!(status, &Status::Measured, "{}", req.name);
    }
    rebuilt.model().clone()
}

pub fn captured(capture: ParametricCapture, omissions: &[&str]) -> ParametricModel {
    match capture {
        ParametricCapture::Complete(model) => {
            assert!(omissions.is_empty());
            model
        }
        ParametricCapture::Partial(partial) => {
            let lost: Vec<_> = partial
                .omissions()
                .iter()
                .map(|item| {
                    assert_eq!(item.what, IntentKind::Requirements);
                    assert_eq!(item.outcome, Outcome::Unsupported);
                    item.why.as_str()
                })
                .collect();
            assert_eq!(lost, omissions);
            partial.into_partial_model()
        }
    }
}
