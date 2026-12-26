//! The benchmark part as files, read back by the format library. No test here says anything about
//! what Fusion does with a file

use cadmpeg_ir::report::export::LoweringOutcome::{Editable, Frozen, Omitted};
use feruscad_kernel::trig::hypot;
use fusion_f3d_experiment::archive::{Contents, Priority, Written, read, volume, write};
use fusion_f3d_experiment::benchmark::Variant;
use fusion_f3d_experiment::lower::lower;
use fusion_f3d_experiment::recipe::{Along, Curve, Part, Recipe, Rule, Sketch, Step};

fn written(variant: Variant, priority: Priority) -> (Written, Contents, f64) {
    let ir = lower(&variant.recipe().unwrap(), &variant.solid().unwrap()).unwrap();
    let written = write(&ir, priority).unwrap();
    let (ir, contents) = read(&written.bytes).unwrap();
    let volume = volume(&ir).unwrap_or(0.0);
    (written, contents, volume)
}

/// How far a sketch is from obeying each rule, for the places in `x`: two per point, one per circle
fn misses(sketch: &Sketch, recipe: &Recipe, x: &[f64]) -> Vec<f64> {
    let points = sketch.points().count();
    let at = |p: fusion_f3d_experiment::recipe::PointId| [x[2 * p.index()], x[2 * p.index() + 1]];
    let curve =
        |c: fusion_f3d_experiment::recipe::CurveId| sketch.curves().nth(c.index()).unwrap().1;
    let circle = |c: fusion_f3d_experiment::recipe::CurveId| {
        let is_circle = |(_, c): &(_, Curve)| matches!(c, Curve::Circle { .. });
        2 * points + sketch.curves().take(c.index()).filter(is_circle).count()
    };
    let gap = |a: [f64; 2], b: [f64; 2]| hypot(a[0] - b[0], a[1] - b[1]);
    let ends = |c| match curve(c) {
        Curve::Line { start, end } => (at(start), at(end)),
        other => panic!("{other:?} is no line"),
    };
    let radius = |c| match curve(c) {
        Curve::Arc { center, start, .. } => gap(at(center), at(start)),
        Curve::Circle { .. } => x[circle(c)],
        Curve::Line { .. } => panic!("a line has no radius"),
    };
    let off_line = |c, p: [f64; 2]| {
        let (a, b) = ends(c);
        ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / gap(a, b)
    };
    let place = |part| match part {
        Part::Origin => [0.0, 0.0],
        Part::Point(p) => at(p),
        Part::Curve(c) => ends(c).0,
    };
    let size = |id| recipe.size_of(id).mm();

    // the two ends of an arc are on one circle without any rule
    let arcs = sketch.curves().filter_map(|(_, c)| match c {
        Curve::Arc { center, start, end } => {
            Some(gap(at(center), at(start)) - gap(at(center), at(end)))
        }
        Curve::Line { .. } | Curve::Circle { .. } => None,
    });
    let rules = sketch.all_rules().iter().flat_map(|rule| match *rule {
        Rule::Coincident(a, Part::Curve(line)) => vec![off_line(line, place(a))],
        Rule::Coincident(a, b) => vec![place(a)[0] - place(b)[0], place(a)[1] - place(b)[1]],
        Rule::Horizontal(line) => vec![ends(line).0[1] - ends(line).1[1]],
        Rule::Vertical(line) => vec![ends(line).0[0] - ends(line).1[0]],
        // the distance from center to line has no slope here, as the contact is on both curves
        Rule::Tangent {
            line,
            arc,
            at: contact,
        } => match curve(arc) {
            Curve::Arc { center, .. } => {
                let ((a, b), c, p) = (ends(line), at(center), at(contact));
                let along = [(b[0] - a[0]) / gap(a, b), (b[1] - a[1]) / gap(a, b)];
                vec![(c[0] - p[0]) * along[0] + (c[1] - p[1]) * along[1]]
            }
            other => panic!("{other:?} is no arc"),
        },
        Rule::SameRadius(a, b) => vec![radius(a) - radius(b)],
        Rule::Radius(arc, id) => vec![radius(arc) - size(id)],
        Rule::Diameter(circle, id) => vec![2.0 * radius(circle) - size(id)],
        Rule::Distance(a, b, along, id) => {
            let measured = match (a, along) {
                (Part::Curve(line), Along::Shortest) => off_line(line, place(b)).abs(),
                (_, Along::Shortest) => gap(place(a), place(b)),
                (_, Along::X) => place(b)[0] - place(a)[0],
                (_, Along::Y) => place(b)[1] - place(a)[1],
            };
            vec![measured - size(id)]
        }
    });
    arcs.chain(rules).collect()
}

/// The reader lists rolled back features in an order of its own
fn sorted(mut features: Vec<String>) -> Vec<String> {
    features.sort();
    features
}

fn rank(mut rows: Vec<Vec<f64>>) -> usize {
    let columns = rows[0].len();
    let mut rank = 0;
    for c in 0..columns {
        let best =
            (rank..rows.len()).max_by(|&a, &b| rows[a][c].abs().total_cmp(&rows[b][c].abs()));
        let Some(best) = best.filter(|&b| rows[b][c].abs() > 1e-6) else {
            continue;
        };
        rows.swap(rank, best);
        let pivot = rows[rank].clone();
        for row in &mut rows[rank + 1..] {
            let factor = row[c] / pivot[c];
            for (value, p) in row.iter_mut().zip(&pivot) {
                *value -= factor * p;
            }
        }
        rank += 1;
    }
    rank
}

#[test]
fn every_sketch_obeys_its_rules_and_has_no_freedom_left() {
    let mut freedoms = Vec::new();
    for variant in Variant::ALL {
        let recipe = variant.recipe().unwrap();
        for step in recipe.steps() {
            let Step::Sketch(id) = *step else { continue };
            let sketch = recipe.sketch_of(id);
            let radii = sketch.curves().filter_map(|(_, c)| match c {
                Curve::Circle { radius, .. } => Some(radius.mm()),
                Curve::Line { .. } | Curve::Arc { .. } => None,
            });
            let now: Vec<f64> = sketch.points().flat_map(|(_, p)| p).chain(radii).collect();
            let still = misses(sketch, &recipe, &now);
            assert!(still.iter().all(|miss| miss.abs() < 1e-12), "{still:?}");

            let slopes: Vec<Vec<f64>> = (0..now.len())
                .map(|i| {
                    let mut moved = now.clone();
                    moved[i] += 1e-6;
                    let after = misses(sketch, &recipe, &moved);
                    after
                        .iter()
                        .zip(&still)
                        .map(|(a, b)| (a - b) / 1e-6)
                        .collect()
                })
                .collect();
            // as many independent equations as unknowns, and no more than are needed
            assert_eq!(rank(slopes), now.len(), "{variant:?}");
            assert_eq!(still.len(), now.len(), "{variant:?}");
            freedoms.push(now.len());
        }
    }
    assert_eq!(freedoms, [27, 8, 3, 8, 2, 8, 2]);
}

#[test]
fn one_sketch_and_one_extrusion_keep_their_recipe_and_their_solid() {
    let (written, contents, volume) = written(Variant::OneSketch, Priority::Solid);
    assert_eq!(written.outcomes, [Editable, Editable]);
    assert_eq!(contents.features, ["Sketch", "Extrude"]);
    assert_eq!((contents.bodies, contents.faces), (1, 11));
    assert_eq!(contents.cylinders.len(), 5);
    for (radius, wanted) in contents.cylinders.iter().zip([3.0, 3.0, 3.0, 3.0, 5.0]) {
        assert!((radius - wanted).abs() < 1e-9, "{radius}");
    }
    for (name, wanted) in [
        ("Width", 60.0),
        ("Depth", 40.0),
        ("Height", 12.0),
        ("HoleDiameter", 10.0),
        ("HoleX", 30.0),
        ("HoleY", 20.0),
        ("CornerRadius", 3.0),
    ] {
        let mut all = contents.parameters.iter();
        let found = all.find(|(n, _)| n == name).map(|(_, value)| *value);
        assert!(
            found.is_some_and(|v| (v - wanted).abs() < 1e-9),
            "{name} is {found:?}"
        );
    }
    // the engine measures flat facets, which leave out a little of the round corners
    assert!(
        (volume - Variant::OneSketch.volume()).abs() < 1.0,
        "{volume}"
    );
}

#[test]
fn a_cut_is_left_out_even_behind_the_timeline_marker() {
    let (written, contents, volume) = written(Variant::CutAfterMarker, Priority::Recipe);
    assert_eq!(written.outcomes, [Editable, Editable, Editable, Omitted]);
    assert_eq!(sorted(contents.features), ["Extrude", "Sketch", "Sketch"]);
    assert_eq!((contents.bodies, contents.faces), (1, 6));
    assert!((volume - 28_800.0).abs() < 1e-6, "{volume}");
}

#[test]
fn a_hole_and_a_fillet_freeze_the_solid_or_go_missing() {
    let (frozen, contents, volume) = written(Variant::Features, Priority::Solid);
    assert_eq!(
        frozen.outcomes,
        [Editable, Frozen, Editable, Frozen, Frozen]
    );
    assert!(
        !contents
            .features
            .iter()
            .any(|f| f == "Hole" || f == "Fillet")
    );
    assert!(
        (volume - Variant::Features.volume()).abs() < 1.0,
        "{volume}"
    );

    let (partial, contents, _) = written(Variant::FeaturesAfterMarker, Priority::Recipe);
    assert_eq!(
        partial.outcomes,
        [Editable, Editable, Editable, Omitted, Omitted]
    );
    assert_eq!(sorted(contents.features), ["Extrude", "Sketch", "Sketch"]);
}
