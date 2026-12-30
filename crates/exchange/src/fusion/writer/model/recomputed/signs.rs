//! Differences that change their sign. What the file says must not depend on the sign now

use super::*;
use crate::{FusionExportError, write_fusion};
use feruscad_files::parametric::{PlannedProfile2d, PlannedSegment2d};

/// An amount that is `start` now, and that an edit of `a` moves past 0
fn apart(kind: fn(f64) -> Formula, start: f64) -> Vec<(&'static str, Formula)> {
    vec![
        ("a", kind(20. + start)),
        ("b", kind(20.)),
        ("offset", of("a") - of("b")),
    ]
}

fn part(
    first: FirstWork,
    then: Vec<PlannedFeature>,
    sizes: Vec<(&str, Formula)>,
) -> ParametricModel {
    let sizes = sizes.into_iter().map(|(name, own)| (key(name), own));
    let first = FirstFeature {
        name: key("stock"),
        work: first,
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(sizes.collect()).unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            ..Default::default()
        },
    )
    .unwrap()
}

fn pad(on: PlannedPlane, sketch: PlannedSketch, height: Formula) -> FirstWork {
    FirstWork::Pad {
        on,
        sketch,
        height,
        origin: StepOrigin::Authored,
    }
}

fn plate() -> FirstWork {
    pad(PlannedPlane::xy(), square(60.), mm(6.))
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

/// All sizes that follow others, and how each step works
fn form(recipe: &Recipe) -> Vec<String> {
    let equations = recipe
        .sizes()
        .filter(|(_, size)| !size.formula().is_fixed());
    let equations =
        equations.map(|(id, size)| format!("{} = {}", size.name(), recipe.equation(id)));
    let rules = recipe.steps().filter_map(|step| match step {
        Step::Sketch(id) => Some(format!("{:?}", recipe.sketch_of(*id).all_rules())),
        _ => None,
    });
    equations.chain(rules).collect()
}

/// Exports the model with the difference at +5, 0 and -5, reads each file back, and changes each one to
/// the other two
fn assert_crosses_zero(label: &str, make: impl Fn(f64) -> ParametricModel) {
    let mut forms = Vec::new();
    for start in [5., 0., -5.] {
        let label = format!("{label} from {start}");
        let model = make(start);
        let rebuilt = model.rebuild().unwrap();
        let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
            .unwrap_or_else(|why| panic!("{label}: {why:?}"));
        assert_eq!(out.editability, crate::FusionEditability::EditableHistory);
        forms.push(form(&written(&model)));
        assert_near(&label, &model, ("a", &[25., 20., 15.]), 1e-5);
    }
    assert_eq!(forms[0], forms[1], "{label}");
    assert_eq!(forms[0], forms[2], "{label}");
}

#[test]
fn a_place_crosses_zero() {
    assert_crosses_zero("place", |start| {
        let at = PlannedRule::At {
            point: key("m"),
            x: of("offset"),
            y: mm(5.),
        };
        let hole = PlannedLoop::Circle {
            center: key("m"),
            radius: mm(2.),
        };
        let near = vec![point("m", start, 5.)];
        let hole = PlannedSketch::new(near, vec![at], hole, vec![]).unwrap();
        let bore = pocket(PlannedPlane::xy_offset(mm(6.)), hole, Depth::Through);
        part(plate(), vec![bore], apart(mm, start))
    });
}

#[test]
fn a_plane_crosses_zero() {
    assert_crosses_zero("plane", |start| {
        let on = PlannedPlane::xy_offset(of("offset"));
        part(pad(on, square(20.), mm(6.)), vec![], apart(mm, start))
    });
}

/// A slanted way of 12 mm from the middle, with a hole at its end
fn polar(start: f64) -> PlannedSketch {
    let (sin, cos) = start.to_radians().sin_cos();
    let at = |name: &str, x| PlannedRule::At {
        point: key(name),
        x: mm(x),
        y: mm(0.),
    };
    PlannedSketch::new(
        vec![
            point("o", 0., 0.),
            point("x", 10., 0.),
            point("m", 12. * cos, 12. * sin),
        ],
        vec![
            at("o", 0.),
            at("x", 10.),
            PlannedRule::Distance {
                a: key("o"),
                b: key("m"),
                length: mm(12.),
            },
            PlannedRule::Angle {
                a: key("o"),
                b: key("x"),
                c: key("o"),
                d: key("m"),
                angle: of("offset"),
            },
        ],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(3.),
        },
        vec![],
    )
    .unwrap()
}

#[test]
fn an_angle_crosses_zero() {
    assert_crosses_zero("angle", |start| {
        let bore = pocket(
            PlannedPlane::xy_offset(mm(6.)),
            polar(start),
            Depth::Through,
        );
        part(plate(), vec![bore], apart(Formula::degrees, start))
    });
}

/// A half round body whose arc bends out by the difference
fn bent(start: f64) -> ParametricModel {
    let path = PlannedProfile2d::Path {
        start: [mm(-8.), mm(0.)],
        segments: vec![
            PlannedSegment2d::LineTo {
                x: mm(-8.),
                y: mm(-20.),
            },
            PlannedSegment2d::LineTo {
                x: mm(8.),
                y: mm(-20.),
            },
            PlannedSegment2d::LineTo {
                x: mm(8.),
                y: mm(0.),
            },
            PlannedSegment2d::ArcTo {
                through: [mm(0.), of("offset")],
                x: mm(-8.),
                y: mm(0.),
            },
        ],
        closed: true,
    };
    let outline = PlannedLoop::Profile2d(Box::new(path));
    let sketch = PlannedSketch::new(vec![], vec![], outline, vec![]).unwrap();
    let first = pad(PlannedPlane::xy(), sketch, mm(4.));
    part(first, vec![], apart(mm, start))
}

#[test]
fn an_arc_without_a_bound_for_its_bend_is_refused() {
    for start in [5., -5.] {
        let rebuilt = bent(start).rebuild().unwrap();
        let why = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap_err();
        let FusionExportError::StrictHistoryRefused { reasons, .. } = why else {
            panic!("{why:?}")
        };
        let mut details = reasons.iter().filter_map(|own| own.consequence.as_deref());
        assert!(details.any(|own| own.contains("on one side of its chord")));
    }
}

#[test]
fn an_arc_follows_its_bend_on_the_side_that_the_design_keeps() {
    let out = above_zero(&bent(5.), [of("offset")]);
    assert_near("out", &out, ("a", &[25., 22., 28., 21.]), 4e-3);
    let inwards = above_zero(&bent(-5.), [-of("offset")]);
    assert_near("in", &inwards, ("a", &[15., 18., 12., 19.]), 4e-3);
}

#[test]
fn a_divisor_needs_a_bound_that_keeps_it_from_zero() {
    let sizes = vec![("gap", mm(5.)), ("tall", mm(20.) * mm(5.) / of("gap"))];
    let open = part(
        pad(PlannedPlane::xy(), square(20.), of("tall")),
        vec![],
        sizes,
    );
    let write = |model: &ParametricModel| {
        let rebuilt = model.rebuild().unwrap();
        write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
    };
    let Err(FusionExportError::StrictHistoryRefused { reasons, .. }) = write(&open) else {
        panic!("expected a refusal")
    };
    let mut details = reasons.iter().filter_map(|own| own.consequence.as_deref());
    assert!(details.any(|own| own.contains("divides by gap")));

    let kept = above_zero(&open, [of("gap")]);
    write(&kept).unwrap();
    assert_near("height", &kept, ("gap", &[4., 10.]), 1e-6);
}

#[test]
fn limits_of_a_whole_number_are_a_loss() {
    let tall = of("rows") * mm(3.);
    let first = pad(PlannedPlane::xy(), square(20.), tall);
    let model = |bounds: Option<std::ops::RangeInclusive<i32>>| {
        let sizes = vec![(key("rows"), Formula::number(4.))];
        let mut sizes = Parameters::new(sizes).unwrap();
        if let Some(bounds) = bounds {
            sizes = sizes.with_integer(&key("rows"), bounds).unwrap();
        }
        let first = FirstFeature {
            name: key("stock"),
            work: first.clone(),
        };
        ParametricModel::new(
            key("design"),
            ModelParts {
                parameters: sizes,
                parts: vec![PlannedPart::single(key("part"), first, vec![])],
                ..Default::default()
            },
        )
        .unwrap()
    };
    let losses = |bounds| {
        let rebuilt = model(bounds).rebuild().unwrap();
        let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
        let own = out.transfers.into_iter();
        own.filter(|own| own.reason == "integer_limits")
            .collect::<Vec<_>>()
    };
    assert!(losses(None).is_empty());
    let [loss] = &losses(Some(1..=12))[..] else {
        panic!("one limit is one loss")
    };
    assert_eq!(loss.item, "rows");
    assert_eq!(loss.outcome, crate::Outcome::Unsupported);
    let why = loss.consequence.as_deref().unwrap();
    assert!(why.contains("from 1 to 12"), "{why}");
}
